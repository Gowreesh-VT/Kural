//! Downloads one file, and continues where an earlier try stopped.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::{Trouble, stopped};

/// A lost connection is tried again this often before the user is told.
const TRIES: u32 = 5;
const TELL_EVERY: u64 = 4 << 20;

#[derive(Clone, Copy)]
pub struct Wanted {
    pub url: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Bytes of this file that are already here.
pub fn have(file: &Wanted, to: &Path) -> u64 {
    if to.is_file() {
        return file.bytes;
    }
    fs::metadata(part(to)).map_or(0, |x| x.len().min(file.bytes))
}

fn part(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

pub struct Fetcher {
    agent: Agent,
    /// Waits this long before the second try, then longer each time.
    wait: Duration,
}

impl Fetcher {
    pub fn new() -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .user_agent("Kural")
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        Self {
            agent: config.into(),
            wait: Duration::from_secs(1),
        }
    }

    /// `more` gets the bytes that were added since its last call.
    pub fn fetch(
        &self,
        file: &Wanted,
        to: &Path,
        stop: &AtomicBool,
        more: &mut dyn FnMut(u64),
    ) -> Result<(), Trouble> {
        if to.is_file() {
            return Ok(());
        }
        fs::create_dir_all(to.parent().unwrap_or(to))?;
        let part = part(to);
        let mut failed = 0;
        loop {
            stopped(stop)?;
            let before = have(file, to);
            if before == file.bytes {
                break;
            }
            match self.go_on(file, &part, before, stop, more) {
                Ok(()) => {}
                Err(Trouble::Offline) => {
                    // Only tries that bring nothing count, so a poor connection still finishes.
                    failed = if have(file, to) > before {
                        1
                    } else {
                        failed + 1
                    };
                    if failed >= TRIES {
                        return Err(Trouble::Offline);
                    }
                    std::thread::sleep(self.wait * failed);
                }
                Err(other) => return Err(other),
            }
        }
        if fs::metadata(&part)?.len() != file.bytes || sha256(&part, stop)? != file.sha256 {
            // Nothing of it can be trusted, so the next try starts from the beginning.
            fs::remove_file(&part)?;
            return Err(Trouble::Damaged);
        }
        fs::rename(&part, to)?;
        Ok(())
    }

    /// Adds to the part that is here, until the end or a problem.
    fn go_on(
        &self,
        file: &Wanted,
        part: &Path,
        from: u64,
        stop: &AtomicBool,
        more: &mut dyn FnMut(u64),
    ) -> Result<(), Trouble> {
        let ask = self.agent.get(file.url);
        let answer = match ask.header("Range", format!("bytes={from}-")).call() {
            Ok(answer) => answer,
            Err(ureq::Error::StatusCode(code)) if code < 500 && code != 429 => {
                return Err(Trouble::Refused(code));
            }
            Err(_) => return Err(Trouble::Offline),
        };
        // Some servers always send the whole file.
        let mut skip = if answer.status() == 206 { 0 } else { from };
        let mut out = OpenOptions::new().create(true).append(true).open(part)?;
        let mut body = answer.into_body().into_reader();
        let (mut buffer, mut at, mut untold) = (vec![0; 1 << 16], from, 0);
        let result = loop {
            if let Err(stopped) = stopped(stop) {
                break Err(stopped);
            }
            let count = match body.read(&mut buffer) {
                Ok(0) if at == file.bytes => break Ok(()),
                Ok(0) => break Err(Trouble::Offline),
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break Err(Trouble::Offline),
            };
            let old = skip.min(count as u64);
            skip -= old;
            let new = &buffer[old as usize..count];
            if at + new.len() as u64 > file.bytes {
                break Err(Trouble::Damaged);
            }
            out.write_all(new).map_err(|error| full(error, file))?;
            at += new.len() as u64;
            untold += new.len() as u64;
            if untold >= TELL_EVERY {
                more(std::mem::take(&mut untold));
            }
        };
        more(untold);
        if matches!(result, Err(Trouble::Damaged)) {
            fs::remove_file(part)?;
        }
        result
    }
}

fn full(error: io::Error, file: &Wanted) -> Trouble {
    match error.kind() {
        io::ErrorKind::StorageFull => Trouble::DiskFull { needed: file.bytes },
        _ => error.into(),
    }
}

fn sha256(path: &Path, stop: &AtomicBool) -> Result<String, Trouble> {
    let (mut file, mut hash) = (File::open(path)?, Sha256::new());
    let mut buffer = vec![0; 1 << 20];
    loop {
        stopped(stop)?;
        match file.read(&mut buffer)? {
            0 => break,
            count => hash.update(&buffer[..count]),
        }
    }
    Ok(hash.finalize().iter().map(|x| format!("{x:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    const TEXT: &[u8] = b"a small model, for testing only";

    /// What the test server does with one request.
    #[derive(Clone, Copy)]
    enum Does {
        /// Sends what was asked for, but hangs up after this many bytes.
        Sends(usize),
        SendsAllOfIt,
        SendsOther,
        Answers(u16),
    }
    use Does::*;

    /// A server on this computer that answers one request after another, and notes the ranges.
    fn server(does: Vec<Does>) -> (&'static str, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(vec![]));
        let notes = asked.clone();
        std::thread::spawn(move || {
            for does in does {
                let (mut stream, _) = listener.accept().unwrap();
                let mut range = String::new();
                for line in BufReader::new(&stream).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(from) = line.strip_prefix("range: bytes=") {
                        range = from.to_owned();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let from: usize = range.trim_end_matches('-').parse().unwrap();
                notes.lock().unwrap().push(range);
                let (code, body, count) = match does {
                    Sends(count) => (206, &TEXT[from..], count),
                    SendsAllOfIt => (200, TEXT, TEXT.len()),
                    SendsOther => (206, &b"another model, of the same size"[from..], 99),
                    Answers(code) => (code, &b""[..], 0),
                };
                let head = format!(
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body[..count.min(body.len())]).unwrap();
            }
        });
        (url.leak(), asked)
    }

    fn get(does: Vec<Does>, part_here: &[u8]) -> (Result<Vec<u8>, Trouble>, Vec<String>, u64) {
        let (url, asked) = server(does);
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("new/model.onnx");
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        if !part_here.is_empty() {
            fs::write(part(&to), part_here).unwrap();
        }
        let sha256 = Sha256::digest(TEXT)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect::<String>()
            .leak();
        let file = Wanted {
            url,
            name: "model.onnx",
            bytes: TEXT.len() as u64,
            sha256,
        };
        let mut fetcher = Fetcher::new();
        fetcher.wait = Duration::ZERO;
        let mut told = 0;
        let result = fetcher.fetch(&file, &to, &AtomicBool::new(false), &mut |x| told += x);
        if result.is_err() {
            assert!(!to.exists());
        }
        let asked = asked.lock().unwrap().clone();
        (result.map(|()| fs::read(&to).unwrap()), asked, told)
    }

    #[test]
    fn downloads_a_file() {
        let (result, asked, told) = get(vec![Sends(99)], b"");
        assert_eq!(result.unwrap(), TEXT);
        assert_eq!(asked, ["0-"]);
        assert_eq!(told, TEXT.len() as u64);
    }

    #[test]
    fn continues_after_a_lost_connection_and_an_earlier_try() {
        let (result, asked, told) = get(vec![Sends(5), Answers(503), Sends(99)], &TEXT[..3]);
        assert_eq!(result.unwrap(), TEXT);
        assert_eq!(asked, ["3-", "8-", "8-"]);
        assert_eq!(told, TEXT.len() as u64 - 3);
    }

    #[test]
    fn copes_with_a_server_that_always_sends_everything() {
        let (result, _, _) = get(vec![SendsAllOfIt], &TEXT[..7]);
        assert_eq!(result.unwrap(), TEXT);
    }

    #[test]
    fn never_uses_a_changed_file() {
        assert_eq!(TEXT.len(), 31);
        let (result, _, _) = get(vec![SendsOther], b"");
        assert!(matches!(result, Err(Trouble::Damaged)));
    }

    #[test]
    fn says_what_went_wrong() {
        let (result, _, _) = get(vec![Answers(404)], b"");
        assert!(matches!(result, Err(Trouble::Refused(404))));
        let (result, asked, _) = get(vec![Answers(500); 5], b"");
        assert!(matches!(result, Err(Trouble::Offline)));
        assert_eq!(asked.len(), 5);
    }

    #[test]
    fn stops_when_asked_and_keeps_what_is_here() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("model.onnx");
        fs::write(part(&to), &TEXT[..4]).unwrap();
        let file = Wanted {
            url: "http://127.0.0.1:1/",
            name: "",
            bytes: TEXT.len() as u64,
            sha256: "",
        };
        let result = Fetcher::new().fetch(&file, &to, &AtomicBool::new(true), &mut |_| {});
        assert!(matches!(result, Err(Trouble::Stopped)));
        assert_eq!(have(&file, &to), 4);
    }
}
