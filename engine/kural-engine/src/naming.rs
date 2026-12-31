//! What the apps call to name people and save their voices (PRD 9.6, 11.6).

use std::cmp::Reverse;
use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::engine::{Engine, Inner, lock};
use crate::pipeline::transcriber::save_work;
use crate::speakers::names::{Print, blend, is_clean};
use crate::speech::{Helper, Trouble};
use crate::store::{Said, Wish, now_ms};
use crate::{Clip, Error, Event, Person, Result, SAMPLE_RATE, Speaker, Track, WhoIs};

/// A clip to learn a voice from. Longer adds little.
const SHORTEST_MS: i64 = 3000;
const LONGEST_MS: i64 = 8000;
/// A pause this short doesn't end a clip.
const PAUSE_MS: i64 = 700;
/// Clips behind one print, and the least sound they must have in all.
const CLIPS: usize = 12;
const LEAST_MS: i64 = 5000;
/// "Who is this?" plays this many.
const TO_HEAR: usize = 3;

#[cfg_attr(feature = "uniffi", uniffi::export)]
impl Engine {
    /// In the order they first spoke. Those without lines are left out.
    pub fn speakers(&self, meeting_id: &str) -> Result<Vec<Speaker>> {
        lock(&self.inner.store).speakers(meeting_id)
    }

    /// Up to three clips of one speaker, from different moments (NAM-1).
    pub fn speaker_clips(&self, speaker_id: &str) -> Result<Vec<Clip>> {
        let (meeting, said) = self.inner.said(speaker_id)?;
        let mut ranges = stretches(&said, speaker_id);
        if ranges.is_empty() {
            // Nothing long and clear, so take what there is.
            ranges = said
                .iter()
                .filter(|l| l.speaker == speaker_id)
                .map(|l| (l.track, l.start_ms, l.end_ms.min(l.start_ms + LONGEST_MS)))
                .collect();
        }
        let (first, last) = match (ranges.first(), ranges.last()) {
            (Some(first), Some(last)) => (first.1, last.1 + 1),
            _ => return Ok(vec![]),
        };
        let part = |start: i64| (start - first) * TO_HEAR as i64 / (last - first);
        let mut clips = Vec::new();
        for i in 0..TO_HEAR as i64 {
            let mut here: Vec<_> = ranges.iter().filter(|r| part(r.1) == i).collect();
            here.sort_by_key(|(_, start, end)| Reverse(end - start));
            let mut best = here.first().copied();
            for range in here.iter().take(4) {
                if self.inner.clean_sound(&meeting, range)?.is_some() {
                    best = Some(range);
                    break;
                }
            }
            clips.extend(best.map(|&(_, start_ms, end_ms)| Clip { start_ms, end_ms }));
        }
        Ok(clips)
    }

    /// Names a speaker. Every action here returns a number for `undo`.
    ///
    /// With `remember`, their voice is saved so later meetings can recognise it. That needs
    /// `agreed`: the user has confirmed that this person said yes (CON-4).
    pub fn assign_speaker(
        &self,
        speaker_id: &str,
        who: WhoIs,
        remember: bool,
        agreed: bool,
    ) -> Result<i64> {
        if remember && !agreed && who != WhoIs::Me {
            return Err(Error::ConsentNeeded);
        }
        let at = remember.then(now_ms);
        self.changed(|store| store.assign(speaker_id, &[], &who, at))
    }

    /// Names every voice of one person at once, with one undo. Only the first one, the voice the
    /// user listened to, can be remembered.
    pub fn assign_speakers(
        &self,
        speaker_ids: Vec<String>,
        who: WhoIs,
        remember: bool,
        agreed: bool,
    ) -> Result<i64> {
        if remember && !agreed && who != WhoIs::Me {
            return Err(Error::ConsentNeeded);
        }
        let (first, others) = speaker_ids.split_first().ok_or(Error::NotNow)?;
        let at = remember.then(now_ms);
        self.changed(|store| store.assign(first, others, &who, at))
    }

    pub fn merge_speakers(&self, from: &str, into: &str) -> Result<i64> {
        self.changed(|store| store.merge_speakers(from, into))
    }

    /// Without `speaker_id`, the line goes to someone new.
    pub fn move_line(&self, line_id: &str, speaker_id: Option<String>) -> Result<i64> {
        self.changed(|store| store.move_line(line_id, speaker_id.as_deref()))
    }

    pub fn undo(&self, change: i64) -> Result<()> {
        self.changed(|store| store.undo(change))?;
        self.after_undo()
    }

    pub fn list_people(&self) -> Result<Vec<Person>> {
        lock(&self.inner.store).people()
    }

    pub fn rename_person(&self, person_id: &str, name: &str, note: Option<String>) -> Result<i64> {
        self.changed(|store| store.rename_person(person_id, name, note.as_deref()))
    }

    pub fn merge_people(&self, from: &str, into: &str) -> Result<i64> {
        self.changed(|store| store.merge_people(from, into))
    }

    /// For good, at once. There is no undo.
    pub fn delete_voice(&self, person_id: &str) -> Result<()> {
        lock(&self.inner.store).delete_voice(person_id)
    }

    /// For good, at once. Their lines stay, as "Speaker N".
    pub fn delete_person(&self, person_id: &str) -> Result<()> {
        lock(&self.inner.store).delete_person(person_id)
    }

    /// Learns the user's own voice from a sample of about 10 seconds, for meetings where people
    /// share one microphone. Takes a few seconds, so don't call it on the main thread.
    pub fn save_my_voice(&self, mut audio: Vec<i16>) -> Result<()> {
        let inner = &self.inner;
        let clear = audio.len() >= 5 * SAMPLE_RATE as usize && is_clean(&audio, &[], false);
        let found = if clear {
            let _one = lock(&inner.saving_voices);
            let mut helper = inner.voice_helper().ok_or(Error::VoicesUnavailable)?;
            inner.features(&mut helper, &audio)
        } else {
            Err(Trouble::Refused(String::new()))
        };
        audio.fill(0);
        let (vector, model) = found.map_err(|e| match e {
            Trouble::Broken => Error::VoicesUnavailable,
            Trouble::Refused(_) => Error::UnclearVoice,
        })?;
        let sealed = inner.seal(&vector).ok_or(Error::VoicesUnavailable)?;
        lock(&inner.store).save_my_voice(&model, &sealed)
    }
}

impl Engine {
    fn changed<T>(&self, act: impl FnOnce(&mut crate::store::Store) -> Result<T>) -> Result<T> {
        let done = act(&mut lock(&self.inner.store))?;
        self.inner.save_voices();
        Ok(done)
    }
}

/// Track, start and end.
type Range = (Track, i64, i64);

/// Where this speaker talks for at least 3 seconds and nobody else on that track does.
fn stretches(said: &[Said], speaker: &str) -> Vec<Range> {
    let mut found: Vec<Range> = Vec::new();
    // Whether the last line on each track can be continued.
    let mut open = [false; 2];
    for line in said {
        let track = line.track as usize;
        if line.speaker != speaker || line.unclear {
            open[track] = false;
            continue;
        }
        let last = found.iter_mut().rfind(|r| r.0 == line.track);
        match last {
            Some(last) if open[track] && line.start_ms - last.2 <= PAUSE_MS => last.2 = line.end_ms,
            _ => found.push((line.track, line.start_ms, line.end_ms)),
        }
        open[track] = true;
    }
    found.retain(|(_, start, end)| end - start >= SHORTEST_MS);
    for range in &mut found {
        range.2 = range.2.min(range.1 + LONGEST_MS);
    }
    found
}

impl Inner {
    fn said(&self, speaker: &str) -> Result<(String, Vec<Said>)> {
        let store = lock(&self.store);
        let meeting = store.meeting_of(speaker)?;
        let said = store.said(&meeting)?;
        Ok((meeting, said))
    }

    /// The sound of one track, if it is clear enough to learn a voice from.
    fn clean_sound(&self, meeting: &str, range: &Range) -> Result<Option<Vec<i16>>> {
        let (track, start, end) = *range;
        let mut sound = self.read_sound(meeting, start, end - start)?;
        let on_mic = track == Track::Mic;
        let (mut own, mut other) = if on_mic {
            (sound.mic, sound.system)
        } else {
            (sound.system, std::mem::take(&mut sound.mic))
        };
        let clean = is_clean(&own, &other, on_mic);
        other.fill(0);
        if !clean {
            own.fill(0);
        }
        Ok(clean.then_some(own))
    }

    fn voice_helper(&self) -> Option<Helper> {
        let (program, arguments) = self.voices.split_first()?;
        self.voice_lock.as_ref()?;
        Some(Helper::new(program.clone(), arguments.to_vec()))
    }

    /// What a clip sounds like, and the model that says so.
    fn features(
        &self,
        helper: &mut Helper,
        audio: &[i16],
    ) -> std::result::Result<(Vec<f32>, String), Trouble> {
        let path = self
            .root
            .join(format!("voice-{}.wav", uuid::Uuid::new_v4()));
        let reply = save_work(&path, audio)
            .map_err(|_| Trouble::Broken)
            .and_then(|()| {
                let request =
                    json!({ "id": "voice", "op": "embed", "path": path.to_string_lossy() });
                helper.ask(&request, Duration::from_secs(60))
            });
        let _ = fs::remove_file(&path);
        let reply = reply?;
        let vector = reply["vector"].as_array().map(|v| {
            v.iter()
                .map(|n| n.as_f64().unwrap_or_default() as f32)
                .collect()
        });
        let model = reply["model"].as_str().map(str::to_owned);
        vector.zip(model).ok_or(Trouble::Broken)
    }

    fn seal(&self, vector: &[f32]) -> Option<Vec<u8>> {
        let plain = vector.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.voice_lock.as_ref()?.seal(plain)
    }

    /// The saved voices that this model can compare.
    pub(crate) fn known_voices(&self, model: &str, with_me: bool) -> Result<Vec<Print>> {
        let Some(key) = &self.voice_lock else {
            return Ok(vec![]);
        };
        let sealed = lock(&self.store).prints(model, with_me)?;
        // One that can't be read was made on another computer. The user confirms people again.
        Ok(sealed
            .into_iter()
            .filter_map(|(person, vector)| {
                let plain = key.unseal(vector)?;
                let numbers = plain.as_chunks::<4>().0.iter();
                Some(Print {
                    person,
                    vector: numbers.map(|b| f32::from_le_bytes(*b)).collect(),
                })
            })
            .collect())
    }

    /// Makes the voices the user asked for, in the background. What isn't finished when Kural
    /// quits is made at the next launch.
    pub(crate) fn save_voices(self: &Arc<Self>) {
        let waiting = lock(&self.store).wishes().is_ok_and(|w| !w.is_empty());
        let Some(mut helper) = self.voice_helper().filter(|_| waiting) else {
            return;
        };
        let inner = self.clone();
        let _ = thread::Builder::new()
            .name("kural-voices".into())
            .spawn(move || {
                let _one = lock(&inner.saving_voices);
                loop {
                    let next = lock(&inner.store).wishes().ok().and_then(|mut w| w.pop());
                    let Some(wish) = next else { return };
                    // Trouble with the helper or a file isn't the voice's fault. Try again later.
                    let Ok(saved) = inner.save_voice(&mut helper, &wish) else {
                        return;
                    };
                    if let Some(saved) = saved {
                        inner.listener.on_event(Event::VoiceRemembered {
                            person_id: wish.person,
                            saved,
                        });
                    }
                }
            });
    }

    /// `None` if the user changed their mind meanwhile.
    fn save_voice(&self, helper: &mut Helper, wish: &Wish) -> Result<Option<bool>> {
        let (_, said) = self.said(&wish.speaker)?;
        let mut ranges = stretches(&said, &wish.speaker);
        ranges.sort_by_key(|(_, start, end)| Reverse(end - start));
        let (mut clips, mut length, mut model) = (Vec::new(), 0, String::new());
        for range in &ranges {
            if clips.len() == CLIPS {
                break;
            }
            let Some(mut sound) = self.clean_sound(&wish.meeting, range)? else {
                continue;
            };
            let found = self.features(helper, &sound);
            sound.fill(0);
            match found {
                Ok((vector, by)) => {
                    clips.push(vector);
                    length += range.2 - range.1;
                    model = by;
                }
                Err(Trouble::Refused(_)) => {}
                Err(Trouble::Broken) => return Err(Error::VoicesUnavailable),
            }
        }
        let print = blend(&clips).filter(|_| length >= LEAST_MS);
        let sealed = match print {
            Some(print) => Some(self.seal(&print).ok_or(Error::VoicesUnavailable)?),
            None => None,
        };
        let wanted = lock(&self.store).grant(wish, sealed.as_deref().map(|s| (&*model, s)))?;
        Ok(wanted.then_some(sealed.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stretch_is_one_person_talking_long_enough() {
        let line = |speaker: &str, start_ms, end_ms, unclear| Said {
            speaker: speaker.into(),
            track: Track::System,
            start_ms,
            end_ms,
            unclear,
        };
        let said = [
            line("a", 0, 2000, false),
            line("a", 2500, 4000, false), // continues
            line("b", 4100, 4300, false),
            line("a", 4400, 6000, false), // too short by itself
            line("a", 9000, 30_000, false),
            line("a", 31_000, 36_000, true),
        ];
        let system = Track::System;
        assert_eq!(
            stretches(&said, "a"),
            [(system, 0, 4000), (system, 9000, 17_000)]
        );
        assert!(stretches(&said, "b").is_empty());
    }
}
