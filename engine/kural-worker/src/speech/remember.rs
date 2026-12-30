//! Lets the part of the model that writes the words remember what it has worked out.
//!
//! As downloaded, it starts again for every piece of a word: it goes through all it has heard and
//! all it has written. That is over 90% of the time a transcript takes. Here it becomes two parts:
//!
//! - `cross.onnx` goes through what was heard, once.
//! - `decoder.onnx` takes only the new pieces, and what it worked out for the earlier ones.
//!
//! The sums are the same, so the words are too.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Result;
use std::path::Path;

use super::prepare::{Fields, Node, Tensor, Value, damaged, put_bytes, put_value, word, write};

/// What the encoder heard.
const SOUND: &str = "encoder_hidden_states";
/// New inputs: the place of each new piece, and which pieces it may look at (0, or `HIDDEN`).
pub const PLACES: &str = "places";
pub const MASK: &str = "mask";
/// What was worked out before goes in as "past_…" and comes out, with the new pieces, as "now_…".
pub const PAST: &str = "past_";
pub const NOW: &str = "now_";

const DECIMAL: u64 = 1;
const WHOLE: u64 = 7;

/// What a value depends on.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum From {
    Nothing,
    Sound,
    Pieces,
}

/// A decimal or whole-number input or output.
fn value(name: &str, kind: u64) -> Vec<u8> {
    let (mut tensor, mut of, mut out) = (vec![], vec![], vec![]);
    put_value(&mut tensor, 1, kind);
    put_bytes(&mut of, 1, &tensor);
    put_bytes(&mut out, 1, name.as_bytes());
    put_bytes(&mut out, 2, &of);
    out
}

/// The name of an input or output.
fn name_of(value: &[u8]) -> Result<&str> {
    for field in Fields(value) {
        if let (1, name, _) = field? {
            return word(name);
        }
    }
    Err(damaged())
}

/// Puts the new part of `name` behind the past one, along `axis`.
fn join(name: &str, new: &str, axis: u64) -> Vec<u8> {
    let (mut out, mut option) = (vec![], vec![]);
    put_bytes(&mut out, 1, format!("{PAST}{name}").as_bytes());
    put_bytes(&mut out, 1, new.as_bytes());
    put_bytes(&mut out, 2, format!("{NOW}{name}").as_bytes());
    put_bytes(&mut out, 4, b"Concat");
    put_bytes(&mut option, 1, b"axis");
    put_value(&mut option, 3, axis);
    put_value(&mut option, 20, 2); // a whole number
    put_bytes(&mut out, 5, &option);
    out
}

/// The same step with its input number `at` taken from somewhere else.
fn take_from(node: &[u8], at: usize, name: &str) -> Result<Vec<u8>> {
    let (mut out, mut place) = (vec![], 0);
    for field in Fields(node) {
        let (number, _, whole) = field?;
        if number == 1 && place == at {
            put_bytes(&mut out, 1, name.as_bytes());
        } else {
            out.extend(whole);
        }
        place += usize::from(number == 1);
    }
    Ok(out)
}

/// Only the steps that `wanted` needs, and the fixed numbers they use.
fn needed<'a>(
    steps: &'a [Vec<u8>],
    tensors: &[(&str, &'a [u8])],
    wanted: impl IntoIterator<Item = String>,
) -> Result<Vec<(u64, Cow<'a, [u8]>)>> {
    let mut wanted: HashSet<String> = wanted.into_iter().collect();
    let mut kept = Vec::new();
    for step in steps.iter().rev() {
        let node = Node::read(step)?;
        if node.outputs.iter().any(|name| wanted.contains(*name)) {
            wanted.extend(node.inputs.iter().map(|name| (*name).to_owned()));
            kept.push((1, Cow::Borrowed(step.as_slice())));
        }
    }
    kept.reverse();
    let used = tensors.iter().filter(|(name, _)| wanted.contains(*name));
    kept.extend(used.map(|(_, bytes)| (5, Cow::Borrowed(*bytes))));
    Ok(kept)
}

/// Makes `cross` and `decoder` out of the whole decoder in `from`.
pub fn split(from: &Path, cross: &Path, decoder: &Path) -> Result<()> {
    let bytes = std::fs::read(from)?;
    let (mut graph, mut head): (&[u8], _) = (&[], Vec::new());
    for field in Fields(&bytes) {
        match field? {
            (7, Value::Bytes(found), _) => graph = found,
            (_, _, whole) => head.extend(whole),
        }
    }
    let (mut steps, mut tensors, mut ends) = (vec![], vec![], vec![]);
    for field in Fields(graph) {
        match field? {
            (1, Value::Bytes(step), _) => steps.push(step),
            (5, Value::Bytes(found), _) => tensors.push((Tensor::read(found)?.name, found)),
            (12, Value::Bytes(end), _) => ends.push(end),
            _ => {}
        }
    }
    let nodes = steps
        .iter()
        .map(|step| Node::read(step))
        .collect::<Result<Vec<_>>>()?;

    let mut made_by = HashMap::new();
    let mut depends = HashMap::from([(SOUND, From::Sound), ("input_ids", From::Pieces)]);
    let mut heard = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let on = |name: &&str| depends.get(name).copied().unwrap_or(From::Nothing);
        let most = node
            .inputs
            .iter()
            .map(on)
            .fold(From::Nothing, |a, b| if b > a { b } else { a });
        if most == From::Pieces {
            for name in &node.inputs {
                if on(name) == From::Sound && !heard.contains(name) {
                    heard.push(*name);
                }
            }
        }
        for name in &node.outputs {
            depends.insert(name, most);
            made_by.insert(*name, i);
        }
    }

    let maker = |name: &str| made_by.get(name).map(|&i| (i, &nodes[i]));
    let mut changed: HashMap<usize, (usize, &str)> = HashMap::new();
    let mut joined: HashMap<usize, (String, &str, u64)> = HashMap::new();
    for (i, node) in nodes.iter().enumerate() {
        // The places of all the pieces, looked up in a table.
        if node.kind == "Gather" && maker(node.inputs[1]).is_some_and(|(_, x)| x.kind == "Expand") {
            changed.insert(i, (1, PLACES));
        }
        // How the pieces look at each other: MatMul(queries, keys), Add the mask, Softmax, MatMul(…, values).
        if node.kind != "MatMul" {
            continue;
        }
        let Some((_, softmax)) = maker(node.inputs[0]).filter(|(_, x)| x.kind == "Softmax") else {
            continue;
        };
        let Some((add, both)) = maker(softmax.inputs[0]).filter(|(_, x)| x.kind == "Add") else {
            continue;
        };
        let scores = |name: &&str| maker(name).filter(|(_, x)| x.kind == "MatMul");
        let Some(side) = both.inputs.iter().position(|x| scores(x).is_some()) else {
            continue;
        };
        let (look, keys) = scores(&both.inputs[side]).ok_or_else(damaged)?;
        changed.insert(add, (1 - side, MASK));
        let layer = joined.len() / 2;
        joined.insert(look, (format!("keys_{layer}"), keys.inputs[1], 3));
        joined.insert(i, (format!("values_{layer}"), node.inputs[1], 2));
    }
    let places = changed.values().filter(|(_, name)| *name == PLACES).count();
    if places != 1 || joined.is_empty() || heard.is_empty() {
        return Err(damaged());
    }

    let mut new_steps = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        if let Some((name, new, axis)) = joined.get(&i) {
            new_steps.push(join(name, new, *axis));
            new_steps.push(take_from(step, 1, &format!("{NOW}{name}"))?);
        } else if let Some((at, name)) = changed.get(&i) {
            new_steps.push(take_from(step, *at, name)?);
        } else {
            new_steps.push(step.to_vec());
        }
    }
    let graph_name = |name: &[u8]| (2, Cow::Owned(name.to_vec()));
    let own = |name: &str, kind| Cow::Owned(value(name, kind));
    let old_steps: Vec<_> = steps.iter().map(|step| step.to_vec()).collect();

    let mut parts = needed(&old_steps, &tensors, heard.iter().map(|x| (*x).to_owned()))?;
    parts.push(graph_name(b"cross"));
    parts.push((11, own(SOUND, DECIMAL)));
    parts.extend(heard.iter().map(|name| (12, own(name, DECIMAL))));
    write(cross, &head, &parts)?;

    let mut names: Vec<_> = joined.into_values().map(|(name, ..)| name).collect();
    names.sort();
    let mut wanted: Vec<_> = names.iter().map(|name| format!("{NOW}{name}")).collect();
    for end in &ends {
        wanted.push(name_of(end)?.to_owned());
    }
    // What was heard comes from the other part now.
    let ours: Vec<_> = new_steps
        .into_iter()
        .filter(|step| Node::read(step).is_ok_and(|x| !x.outputs.iter().any(|o| heard.contains(o))))
        .collect();
    let mut parts = needed(&ours, &tensors, wanted)?;
    parts.push(graph_name(b"decoder"));
    parts.push((11, own("input_ids", WHOLE)));
    parts.push((11, own(PLACES, WHOLE)));
    parts.push((11, own(MASK, DECIMAL)));
    parts.extend(heard.iter().map(|name| (11, own(name, DECIMAL))));
    parts.extend(ends.iter().map(|end| (12, Cow::Borrowed(*end))));
    for name in &names {
        parts.push((11, own(&format!("{PAST}{name}"), DECIMAL)));
        parts.push((12, own(&format!("{NOW}{name}"), DECIMAL)));
    }
    write(decoder, &head, &parts)
}

#[cfg(test)]
mod tests {
    use super::super::prepare::tensor;
    use super::super::prepare::tests::node;
    use super::*;

    /// One layer: the pieces look at each other, then at the sound.
    fn whole(with_places: bool) -> Vec<u8> {
        let places = if with_places { "Expand" } else { "Other" };
        let steps = [
            node("Shape", &["input_ids"], &["size"]),
            node(places, &["size"], &["where"]),
            node("Gather", &["table", "where"], &["x"]),
            node("Trilu", &["size"], &["old_mask"]),
            node("Cast", &["old_mask"], &["old_mask_2"]),
            node("Relu", &["x"], &["k"]),
            node("Relu", &["x"], &["v"]),
            node("MatMul", &["x", "k"], &["look"]),
            node("Add", &["look", "old_mask_2"], &["masked"]),
            node("Softmax", &["masked"], &["share"]),
            node("MatMul", &["share", "v"], &["own"]),
            node("MatMulNBits", &[SOUND, "w"], &["sound_k"]),
            node("Unused", &[SOUND], &["nothing"]),
            node("MatMul", &["own", "sound_k"], &["sound_look"]),
            node("Softmax", &["sound_look"], &["sound_share"]),
            node("MatMul", &["sound_share", "sound_k"], &["logits"]),
        ];
        let mut graph = Vec::new();
        for step in &steps {
            put_bytes(&mut graph, 1, step);
        }
        for name in ["table", "w"] {
            put_bytes(&mut graph, 5, &tensor(name, 1, &[1], &[0; 4]));
        }
        put_bytes(&mut graph, 11, &value("input_ids", WHOLE));
        put_bytes(&mut graph, 11, &value(SOUND, DECIMAL));
        let mut end = value("logits", DECIMAL);
        put_bytes(&mut end, 2, &[8, 0xf0, 0x37]); // its size, 7152, isn't text
        put_bytes(&mut graph, 12, &end);
        put_bytes(&mut graph, 13, &value("own", DECIMAL));
        let mut model = Vec::new();
        put_value(&mut model, 1, 8);
        put_bytes(&mut model, 7, &graph);
        model
    }

    /// Each step as "kind(inputs) -> outputs", then the names of the other parts, by field.
    type Model = (Vec<String>, HashMap<u64, Vec<String>>);

    fn read(path: &Path) -> Model {
        let bytes = std::fs::read(path).unwrap();
        let graph = Fields(&bytes).find_map(|field| match field.unwrap() {
            (7, Value::Bytes(graph), _) => Some(graph),
            _ => None,
        });
        let (mut steps, mut names) = (vec![], HashMap::<_, Vec<_>>::new());
        for field in Fields(graph.unwrap()) {
            let (number, Value::Bytes(part), _) = field.unwrap() else {
                panic!("a number");
            };
            let name = match number {
                1 => {
                    let Node {
                        inputs,
                        outputs,
                        kind,
                    } = Node::read(part).unwrap();
                    steps.push(format!(
                        "{kind}({}) -> {}",
                        inputs.join(", "),
                        outputs.join(", ")
                    ));
                    continue;
                }
                2 => continue,
                5 => Tensor::read(part).unwrap().name,
                _ => name_of(part).unwrap(),
            };
            names.entry(number).or_default().push(name.to_owned());
        }
        (steps, names)
    }

    fn split_up(model: &[u8]) -> Result<[Model; 2]> {
        let folder = tempfile::tempdir()?;
        let [from, cross, decoder] = ["a", "b", "c"].map(|name| folder.path().join(name));
        std::fs::write(&from, model)?;
        split(&from, &cross, &decoder)?;
        Ok([read(&cross), read(&decoder)])
    }

    #[test]
    fn the_sound_is_gone_through_once_and_the_pieces_are_remembered() {
        let [(cross, cross_names), (decoder, names)] = split_up(&whole(true)).unwrap();
        assert_eq!(cross, ["MatMulNBits(encoder_hidden_states, w) -> sound_k"]);
        assert_eq!(cross_names[&5], ["w"]);
        assert_eq!(cross_names[&11], [SOUND]);
        assert_eq!(cross_names[&12], ["sound_k"]);
        assert_eq!(
            decoder,
            [
                "Gather(table, places) -> x",
                "Relu(x) -> k",
                "Relu(x) -> v",
                "Concat(past_keys_0, k) -> now_keys_0",
                "MatMul(x, now_keys_0) -> look",
                "Add(look, mask) -> masked",
                "Softmax(masked) -> share",
                "Concat(past_values_0, v) -> now_values_0",
                "MatMul(share, now_values_0) -> own",
                "MatMul(own, sound_k) -> sound_look",
                "Softmax(sound_look) -> sound_share",
                "MatMul(sound_share, sound_k) -> logits",
            ]
        );
        assert_eq!(names[&5], ["table"]);
        let inputs = [
            "input_ids",
            PLACES,
            MASK,
            "sound_k",
            "past_keys_0",
            "past_values_0",
        ];
        assert_eq!(names[&11], inputs);
        assert_eq!(names[&12], ["logits", "now_keys_0", "now_values_0"]);
    }

    #[test]
    fn refuses_a_model_it_does_not_know() {
        assert!(split_up(&whole(false)).is_err());
        assert!(split_up(&[]).is_err());
    }
}
