//! Finds the same people again across blocks of a meeting (SPK-4, SPK-5).
//! The model hears one block at a time during the call. Only this part waits for the end.

use serde_json::Value;

use super::Turn;

/// Voices at least this alike are one person. On the practice calls, anything from 0.35 to 0.6
/// gave the same result.
const ALIKE: f32 = 0.5;
/// The model often hears one person as two in the same block, so those may be joined too, but
/// only if they are this alike. On a real call the same person was usually above 0.7 and others
/// below 0.2. Different practice voices reached 0.71, so this stays above that.
const ALIKE_IN_BLOCK: f32 = 0.75;
/// Someone who said less than this in the whole meeting is most likely a piece of someone else.
const LITTLE: f32 = 10.0;
const ALIKE_IF_LITTLE: f32 = 0.3;
/// So is someone under this who said less than a tenth of what the other one did. On a real call
/// such pieces were 0.41 to 0.64 like the person they came from, and under 0.1 like the other.
const SMALL: f32 = 30.0;
const SMALL_SHARE: f32 = 0.1;
const ALIKE_IF_SMALL: f32 = 0.4;

/// What the voice helper said about one block. Voice numbers mean nothing outside it.
pub struct Block {
    /// On the meeting's timeline.
    pub turns: Vec<Turn>,
    pub voices: Vec<Voice>,
}

pub struct Voice {
    pub voice: i64,
    /// How much sound its features come from.
    pub seconds: f32,
    pub vector: Vec<f32>,
}

impl Block {
    /// Reads a helper's reply. `None` if it isn't one.
    pub fn read(reply: &Value, start_ms: i64) -> Option<Self> {
        let turns = reply["turns"].as_array()?.iter().map(|t| {
            Some(Turn {
                start_ms: start_ms + t["start_ms"].as_i64()?,
                end_ms: start_ms + t["end_ms"].as_i64()?,
                voice: t["voice"].as_i64()?,
            })
        });
        let voices = reply["voices"].as_array()?.iter().map(|v| {
            let numbers = v["vector"].as_array()?.iter();
            Some(Voice {
                voice: v["voice"].as_i64()?,
                seconds: v["seconds"].as_f64()? as f32,
                vector: numbers
                    .map(|n| Some(n.as_f64()? as f32))
                    .collect::<Option<_>>()?,
            })
        });
        Some(Self {
            turns: turns.collect::<Option<_>>()?,
            voices: voices.collect::<Option<_>>()?,
        })
    }
}

struct Group {
    /// (block, voice)
    members: Vec<(usize, i64)>,
    /// Sum of the members' unit vectors, weighted by their seconds.
    sum: Vec<f32>,
    seconds: f32,
    /// All the time they talked, also where the features don't come from.
    talked: f32,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The average likeness of two groups.
fn likeness(a: &Group, b: &Group) -> f32 {
    dot(&a.sum, &b.sum) / (a.seconds * b.seconds)
}

/// How alike two groups must be to become one.
fn needed(a: &Group, b: &Group) -> f32 {
    let shared = a
        .members
        .iter()
        .any(|(block, _)| b.members.iter().any(|(other, _)| other == block));
    if shared { ALIKE_IN_BLOCK } else { ALIKE }
}

/// Like `needed`, once everyone who talked a lot is known.
fn needed_at_last(a: &Group, b: &Group) -> f32 {
    let (less, more) = (a.talked.min(b.talked), a.talked.max(b.talked));
    if less < LITTLE {
        ALIKE_IF_LITTLE
    } else if less < SMALL && less < more * SMALL_SHARE {
        ALIKE_IF_SMALL
    } else {
        needed(a, b)
    }
}

/// Joins the two most alike groups, again and again, until none are alike enough.
fn join(groups: &mut [Option<Group>], needed: fn(&Group, &Group) -> f32) {
    let count = groups.len();
    let compare = |groups: &[Option<Group>], a: usize, b: usize| {
        let (a, b) = (groups[a].as_ref()?, groups[b].as_ref()?);
        Some(likeness(a, b)).filter(|&l| l >= needed(a, b))
    };
    // table[a][b] for a < b. Only the joined group's entries change each time.
    let mut table: Vec<Vec<Option<f32>>> = (0..count)
        .map(|a| {
            (0..count)
                .map(|b| if a < b { compare(groups, a, b) } else { None })
                .collect()
        })
        .collect();
    let closest = |row: &[Option<f32>]| {
        let known = row.iter().enumerate();
        known
            .filter_map(|(b, l)| Some(((*l)?, b)))
            .max_by(|x, y| x.0.total_cmp(&y.0))
    };
    // The closest other group in each row, so that joining two doesn't mean looking at every pair.
    let mut nearest: Vec<Option<(f32, usize)>> = table.iter().map(|row| closest(row)).collect();
    loop {
        let best = nearest
            .iter()
            .enumerate()
            .filter_map(|(a, n)| n.map(|(l, b)| (l, a, b)))
            .max_by(|x, y| x.0.total_cmp(&y.0));
        let Some((_, a, b)) = best else { break };
        if let Some(gone) = groups[b].take()
            && let Some(kept) = &mut groups[a]
        {
            kept.members.extend(gone.members);
            kept.seconds += gone.seconds;
            kept.talked += gone.talked;
            for (x, y) in kept.sum.iter_mut().zip(gone.sum) {
                *x += y;
            }
        }
        for other in 0..count {
            for (x, y) in [(a.min(other), a.max(other)), (b.min(other), b.max(other))] {
                if x != y {
                    table[x][y] = compare(groups, x, y);
                }
            }
        }
        for (row, near) in nearest.iter_mut().enumerate() {
            let changed = row == a || row == b || near.is_some_and(|(_, n)| n == a || n == b);
            if changed {
                *near = closest(&table[row]);
            } else if let Some(new) = table[row][a]
                && near.is_none_or(|(l, _)| new > l)
            {
                *near = Some((new, a));
            }
        }
    }
}

/// Joins the blocks' turns, with one number for each person in the whole meeting.
/// A voice too short to have features is left out, so its words go to the nearest known voice.
/// Also returns what each person sounds like.
pub fn group(blocks: &[Block]) -> (Vec<Turn>, Vec<Voice>) {
    let mut groups: Vec<Option<Group>> = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        for voice in &block.voices {
            let length = dot(&voice.vector, &voice.vector).sqrt();
            if length > 0.0 && voice.seconds > 0.0 {
                let own = block.turns.iter().filter(|t| t.voice == voice.voice);
                groups.push(Some(Group {
                    members: vec![(i, voice.voice)],
                    sum: voice
                        .vector
                        .iter()
                        .map(|x| x / length * voice.seconds)
                        .collect(),
                    seconds: voice.seconds,
                    talked: own.map(|t| (t.end_ms - t.start_ms) as f32).sum::<f32>() / 1000.0,
                }));
            }
        }
    }
    join(&mut groups, needed);
    join(&mut groups, needed_at_last);
    let person = |block: usize, voice: i64| {
        groups
            .iter()
            .flatten()
            .position(|g| g.members.contains(&(block, voice)))
    };
    let mut turns = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        for turn in &block.turns {
            if let Some(person) = person(i, turn.voice) {
                turns.push(Turn {
                    voice: person as i64,
                    ..turn.clone()
                });
            }
        }
    }
    let voices = groups.iter().flatten().enumerate().map(|(i, g)| Voice {
        voice: i as i64,
        seconds: g.seconds,
        vector: g.sum.clone(),
    });
    (turns, voices.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(start_ms: i64, voices: &[(i64, [f32; 3])]) -> Block {
        Block {
            turns: voices
                .iter()
                .enumerate()
                .map(|(i, (voice, _))| Turn {
                    start_ms: start_ms + i as i64 * 1000,
                    end_ms: start_ms + i as i64 * 1000 + 1000,
                    voice: *voice,
                })
                .collect(),
            voices: voices
                .iter()
                .map(|&(voice, vector)| Voice {
                    voice,
                    seconds: 5.0,
                    vector: vector.to_vec(),
                })
                .collect(),
        }
    }

    fn who(blocks: &[Block]) -> Vec<i64> {
        group(blocks).0.iter().map(|t| t.voice).collect()
    }

    #[test]
    fn finds_people_again_whatever_number_a_block_gave_them() {
        let (a, b, c) = ([1.0, 0.1, 0.0], [0.0, 1.0, 0.1], [0.1, 0.0, 2.0]);
        let got = who(&[
            block(0, &[(0, a), (1, b)]),
            block(60_000, &[(0, b), (1, c), (2, a)]),
            block(120_000, &[(5, c)]),
        ]);
        assert_eq!(got[0], got[4]);
        assert_eq!(got[1], got[2]);
        assert_eq!(got[3], got[5]);
        assert!(got[0] != got[1] && got[1] != got[3] && got[0] != got[3]);
    }

    #[test]
    fn joins_voices_of_one_block_only_if_they_are_very_alike() {
        let (a, close, far) = ([1.0, 0.0, 0.0], [0.9, 0.4, 0.0], [0.7, 0.7, 0.0]);
        let long = |start, voices: &[(i64, [f32; 3])]| {
            let mut block = block(start, voices);
            for (i, turn) in block.turns.iter_mut().enumerate() {
                turn.start_ms = start + i as i64 * 20_000;
                turn.end_ms = turn.start_ms + 20_000;
            }
            block
        };
        let got = who(&[long(0, &[(0, a), (1, close)]), long(60_000, &[(0, a)])]);
        assert!(got[0] == got[1] && got[1] == got[2]);
        let got = who(&[long(0, &[(0, a), (1, far)]), long(60_000, &[(0, a)])]);
        assert_ne!(got[0], got[1]);
        assert_eq!(got[0], got[2]);
        // The same voice with only a second of talk is a piece of the first.
        let got = who(&[block(0, &[(0, a), (1, far)]), long(60_000, &[(0, a)])]);
        assert!(got.iter().all(|&g| g == got[0]));
        // But not a voice that is nothing like it.
        let got = who(&[block(0, &[(0, a), (1, [0.0, 0.0, 1.0])])]);
        assert_ne!(got[0], got[1]);
    }

    #[test]
    fn a_small_piece_of_someone_who_talked_a_lot_is_joined() {
        let (a, near, other) = ([1.0, 0.0, 0.0], [0.45, 0.89, 0.0], [0.0, 0.0, 1.0]);
        // Each talks for this many seconds, one after another, in one block.
        let talk = |voices: &[([f32; 3], i64)]| {
            let numbered: Vec<_> = (0..).zip(voices.iter().map(|v| v.0)).collect();
            let mut block = block(0, &numbered);
            let mut at = 0;
            for (turn, (_, seconds)) in block.turns.iter_mut().zip(voices) {
                (turn.start_ms, turn.end_ms) = (at, at + seconds * 1000);
                at = turn.end_ms;
            }
            who(&[block])
        };
        let got = talk(&[(a, 300), (near, 15), (other, 15)]);
        assert_eq!(got[0], got[1]);
        assert_ne!(got[0], got[2]);
        // Someone who talked about as much is someone else.
        let got = talk(&[(a, 60), (near, 15)]);
        assert_ne!(got[0], got[1]);
        // So is someone who talked for a while, in a long call.
        let got = talk(&[(a, 900), (near, 40)]);
        assert_ne!(got[0], got[1]);
    }

    #[test]
    fn a_voice_without_features_is_left_out() {
        let mut only = block(0, &[(0, [1.0, 0.0, 0.0]), (1, [0.0, 1.0, 0.0])]);
        only.voices.pop();
        assert_eq!(group(&[only]).0.len(), 1);
        assert!(group(&[]).0.is_empty());
    }

    #[test]
    fn a_long_call_with_many_voices_is_quick() {
        let blocks: Vec<Block> = (0..240)
            .map(|i| {
                let voices: Vec<_> = (0..5i64)
                    .map(|v| {
                        let mut vector = [0.2, 0.2, 0.2];
                        vector[v as usize % 3] = if v < 3 { 1.0 } else { -1.0 };
                        (v, vector)
                    })
                    .collect();
                block(i * 60_000, &voices)
            })
            .collect();
        let start = std::time::Instant::now();
        let turns = group(&blocks).0;
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
        let mut people: Vec<i64> = turns.iter().map(|t| t.voice).collect();
        people.sort_unstable();
        people.dedup();
        assert_eq!(people.len(), 5);
    }
}
