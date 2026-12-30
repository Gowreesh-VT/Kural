//! Which app is the call? Works from a list of programs, so it can be tested anywhere.

use crate::App;

/// Program, name, and whether it's a browser.
const KNOWN: [(&str, &str, bool); 21] = [
    ("zoom.exe", "Zoom", false),
    ("ms-teams.exe", "Microsoft Teams", false),
    ("teams.exe", "Microsoft Teams", false),
    ("whatsapp.exe", "WhatsApp", false),
    ("whatsapp.root.exe", "WhatsApp", false),
    ("discord.exe", "Discord", false),
    ("slack.exe", "Slack", false),
    ("webex.exe", "Webex", false),
    ("ciscocollabhost.exe", "Webex", false),
    ("skype.exe", "Skype", false),
    ("telegram.exe", "Telegram", false),
    ("signal.exe", "Signal", false),
    ("chrome.exe", "Google Chrome", true),
    ("msedge.exe", "Microsoft Edge", true),
    ("firefox.exe", "Firefox", true),
    ("brave.exe", "Brave", true),
    ("opera.exe", "Opera", true),
    ("vivaldi.exe", "Vivaldi", true),
    ("zen.exe", "Zen", true),
    ("arc.exe", "Arc", true),
    ("comet.exe", "Comet", true),
];

/// Parts of Windows that make sound for others, or for nobody.
const SYSTEM: [&str; 6] = [
    "",
    "system",
    "svchost.exe",
    "audiodg.exe",
    "explorer.exe",
    "rundll32.exe",
];
/// Shows web pages inside other apps, such as WhatsApp.
const INSIDE_OTHERS: &str = "msedgewebview2.exe";

#[derive(Clone, Debug)]
pub struct Process {
    pub id: u32,
    pub parent: u32,
    /// Its program, in small letters.
    pub program: String,
}

/// A process that Windows lists as using sound.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub process: u32,
    pub mic: bool,
    pub plays: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub app: App,
    /// Recording this process and those it started records the whole app.
    pub root: u32,
    pub known: bool,
    pub mic: bool,
    pub plays: bool,
}

fn known(program: &str) -> Option<&'static (&'static str, &'static str, bool)> {
    KNOWN.iter().find(|app| app.0 == program)
}

fn parent<'a>(all: &'a [Process], of: &Process) -> Option<&'a Process> {
    all.iter().find(|p| p.id == of.parent && p.id != of.id)
}

/// The app's first process: helpers are started by it.
fn root<'a>(all: &'a [Process], id: u32) -> Option<&'a Process> {
    let start = all.iter().find(|p| p.id == id)?;
    let up = |from: &'a Process| {
        std::iter::successors(Some(from), |p| parent(all, p)).take(12) // a broken list may go in circles
    };
    // The nearest app Kural knows. An app opened from a link in the browser isn't the browser.
    let from = up(start)
        .find(|p| known(&p.program).is_some())
        .or_else(|| up(start).find(|p| p.program != INSIDE_OTHERS))?;
    up(from).take_while(|p| p.program == from.program).last()
}

/// Every app that uses sound, call apps first.
pub fn find(all: &[Process], sounds: &[Sound], own: u32) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for sound in sounds {
        let Some(root) = root(all, sound.process) else {
            continue;
        };
        if root.id == own || SYSTEM.contains(&root.program.as_str()) {
            continue;
        }
        if let Some(app) = found.iter_mut().find(|x| x.app.id == root.program) {
            app.mic |= sound.mic;
            app.plays |= sound.plays;
            continue;
        }
        let known = known(&root.program);
        let name = known.map_or_else(|| title(&root.program), |app| app.1.into());
        found.push(Found {
            app: App {
                id: root.program.clone(),
                name,
                is_browser: known.is_some_and(|app| app.2),
            },
            root: root.id,
            known: known.is_some(),
            mic: sound.mic,
            plays: sound.plays,
        });
    }
    found.sort_by_key(|x| (!x.known, x.app.name.clone()));
    found
}

/// "obs64.exe" becomes "Obs64".
fn title(program: &str) -> String {
    let name = program.trim_end_matches(".exe");
    let mut letters = name.chars();
    let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
    first.unwrap_or_default() + letters.as_str()
}

/// The call that is going on now (REC-14), if any.
pub fn current(found: &[Found]) -> Option<&Found> {
    let pick = |test: fn(&Found) -> bool| found.iter().find(|x| x.known && test(x));
    // A browser may only be playing a video, so it counts only if it uses the microphone.
    pick(|x| !x.app.is_browser && x.mic)
        .or_else(|| pick(|x| x.mic))
        .or_else(|| pick(|x| !x.app.is_browser && x.plays))
}

/// Where the app is now. Call apps start again during a call, and then have a new process.
pub fn place(all: &[Process], app: &App) -> Option<u32> {
    let one = all.iter().find(|p| p.program == app.id)?;
    root(all, one.id).map(|p| p.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processes(list: &[(u32, u32, &str)]) -> Vec<Process> {
        list.iter()
            .map(|&(id, parent, program)| Process {
                id,
                parent,
                program: program.into(),
            })
            .collect()
    }

    fn sound(process: u32, mic: bool, plays: bool) -> Sound {
        Sound {
            process,
            mic,
            plays,
        }
    }

    #[test]
    fn a_helper_belongs_to_the_app_that_started_it() {
        let all = processes(&[
            (1, 0, "explorer.exe"),
            (10, 1, "ms-teams.exe"),
            (11, 10, "ms-teams_modulehost.exe"),
            (20, 1, "whatsapp.root.exe"),
            (21, 20, "msedgewebview2.exe"),
            (22, 21, "msedgewebview2.exe"),
            (30, 1, "chrome.exe"),
            (31, 30, "chrome.exe"),
        ]);
        let found = find(
            &all,
            &[
                sound(11, true, true),
                sound(22, false, true),
                sound(31, false, true),
            ],
            99,
        );
        let roots: Vec<_> = found
            .iter()
            .map(|x| (x.app.name.as_str(), x.root))
            .collect();
        assert_eq!(
            roots,
            [
                ("Google Chrome", 30),
                ("Microsoft Teams", 10),
                ("WhatsApp", 20)
            ]
        );
    }

    #[test]
    fn an_app_opened_from_the_browser_is_not_the_browser() {
        let all = processes(&[(30, 1, "chrome.exe"), (40, 30, "zoom.exe")]);
        let found = find(&all, &[sound(40, true, true)], 99);
        assert_eq!((found[0].app.id.as_str(), found[0].root), ("zoom.exe", 40));
    }

    #[test]
    fn a_video_in_the_browser_is_not_a_call() {
        let all = processes(&[(30, 1, "chrome.exe"), (40, 1, "zoom.exe")]);
        let video = find(&all, &[sound(30, false, true)], 99);
        assert_eq!(current(&video), None);
        let meet = find(&all, &[sound(30, true, true)], 99);
        assert_eq!(current(&meet).unwrap().app.id, "chrome.exe");
        let both = find(&all, &[sound(30, true, true), sound(40, false, true)], 99);
        assert_eq!(current(&both).unwrap().app.id, "chrome.exe");
        let zoom = find(&all, &[sound(30, false, true), sound(40, false, true)], 99);
        assert_eq!(current(&zoom).unwrap().app.id, "zoom.exe");
    }

    #[test]
    fn leaves_out_windows_and_kural() {
        let all = processes(&[
            (5, 0, "svchost.exe"),
            (6, 1, "kural.exe"),
            (7, 1, "vlc.exe"),
        ]);
        let sounds = [
            sound(5, false, true),
            sound(6, false, true),
            sound(7, false, true),
            sound(8, true, true), // already gone
        ];
        let found = find(&all, &sounds, 6);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].app.name.as_str(), found[0].known), ("Vlc", false));
        assert_eq!(current(&found), None);
    }

    #[test]
    fn finds_an_app_that_started_again() {
        let app = App {
            id: "ms-teams.exe".into(),
            name: "Microsoft Teams".into(),
            is_browser: false,
        };
        let all = processes(&[(52, 50, "ms-teams.exe"), (50, 1, "ms-teams.exe")]);
        assert_eq!(place(&all, &app), Some(50));
        assert_eq!(place(&[], &app), None);
        // A broken list doesn't hang it.
        let circle = processes(&[(1, 2, "ms-teams.exe"), (2, 1, "ms-teams.exe")]);
        assert!(place(&circle, &app).is_some());
    }
}
