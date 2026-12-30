//! Rewrites the downloaded model so that PCs hear as well as Macs.
//!
//! The download rounds all of a piece's sound with one scale. On Apple chips ONNX Runtime uses a
//! finer method by itself. Elsewhere it doesn't, and the model then leaves words out: 20% word
//! errors on a practice call, not 1%. `MatMulNBits` rounds every moment on its own, everywhere.
//! The weights keep their values. Only their order changes.
//!
//! An ONNX file is a protobuf message. Only the few fields used here are read, and everything
//! else is copied as it is.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Error, ErrorKind, Result, Write};
use std::path::Path;

/// Weights that share a scale. The fastest size on PCs.
const BLOCK: usize = 32;
const INT8: u64 = 3;
const FLOAT: u64 = 1;
const UINT8: u64 = 2;

pub(super) fn damaged() -> Error {
    Error::new(ErrorKind::InvalidData, "not the expected model")
}

// Reading

#[derive(Clone, Copy)]
pub(super) enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

/// One field: its number, its value and all its bytes.
pub(super) type Field<'a> = (u64, Value<'a>, &'a [u8]);

pub(super) struct Fields<'a>(pub(super) &'a [u8]);

pub(super) fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(value);
        }
    }
    None
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<Field<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let whole = self.0;
        let mut rest = whole;
        let mut read = || {
            let key = number(&mut rest)?;
            let size = match key & 7 {
                0 => return Some((key >> 3, Value::Number(number(&mut rest)?))),
                1 => 8,
                2 => usize::try_from(number(&mut rest)?).ok()?,
                5 => 4,
                _ => return None,
            };
            let (value, after) = rest.split_at_checked(size)?;
            rest = after;
            Some((key >> 3, Value::Bytes(value)))
        };
        let Some((field, value)) = read() else {
            self.0 = &[];
            return Some(Err(damaged()));
        };
        self.0 = rest;
        Some(Ok((field, value, &whole[..whole.len() - rest.len()])))
    }
}

pub(super) fn word(value: Value<'_>) -> Result<&str> {
    match value {
        Value::Bytes(bytes) => std::str::from_utf8(bytes).map_err(|_| damaged()),
        Value::Number(_) => Err(damaged()),
    }
}

#[derive(Default)]
pub(super) struct Node<'a> {
    pub(super) inputs: Vec<&'a str>,
    pub(super) outputs: Vec<&'a str>,
    pub(super) kind: &'a str,
}

impl<'a> Node<'a> {
    pub(super) fn read(bytes: &'a [u8]) -> Result<Self> {
        let mut node = Self::default();
        for field in Fields(bytes) {
            match field? {
                (1, value, _) => node.inputs.push(word(value)?),
                (2, value, _) => node.outputs.push(word(value)?),
                (4, value, _) => node.kind = word(value)?,
                _ => {}
            }
        }
        Ok(node)
    }
}

#[derive(Default)]
pub(super) struct Tensor<'a> {
    pub(super) name: &'a str,
    kind: u64,
    shape: Vec<usize>,
    raw: &'a [u8],
}

impl<'a> Tensor<'a> {
    pub(super) fn read(bytes: &'a [u8]) -> Result<Self> {
        let mut tensor = Self::default();
        for field in Fields(bytes) {
            match field? {
                (1, Value::Number(size), _) => tensor.shape.push(size as usize),
                (1, Value::Bytes(mut sizes), _) => {
                    while !sizes.is_empty() {
                        let size = number(&mut sizes).ok_or_else(damaged)?;
                        tensor.shape.push(size as usize);
                    }
                }
                (2, Value::Number(kind), _) => tensor.kind = kind,
                (8, value, _) => tensor.name = word(value)?,
                // Its values: decimals, small whole numbers, or as they are in memory.
                (4 | 5 | 9, Value::Bytes(raw), _) => tensor.raw = raw,
                _ => {}
            }
        }
        Ok(tensor)
    }
}

// Writing

fn put_number(out: &mut Vec<u8>, mut value: u64) {
    while value > 127 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

pub(super) fn put_value(out: &mut Vec<u8>, field: u64, value: u64) {
    put_number(out, field << 3);
    put_number(out, value);
}

pub(super) fn put_bytes(out: &mut Vec<u8>, field: u64, value: &[u8]) {
    put_number(out, field << 3 | 2);
    put_number(out, value.len() as u64);
    out.extend(value);
}

pub(super) fn tensor(name: &str, kind: u64, shape: &[usize], raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 100);
    for &size in shape {
        put_value(&mut out, 1, size as u64);
    }
    put_value(&mut out, 2, kind);
    put_bytes(&mut out, 8, name.as_bytes());
    put_bytes(&mut out, 9, raw);
    out
}

/// Multiplies `input` by weights of `size` (inputs, outputs).
fn multiply(input: &str, weights: &str, output: &str, size: (usize, usize)) -> Vec<u8> {
    let mut out = Vec::new();
    put_bytes(&mut out, 1, input.as_bytes());
    put_bytes(&mut out, 1, weights.as_bytes());
    put_bytes(&mut out, 1, scales(weights).as_bytes());
    put_bytes(&mut out, 2, output.as_bytes());
    put_bytes(&mut out, 4, b"MatMulNBits");
    let options = [
        ("K", size.0),
        ("N", size.1),
        ("bits", 8),
        ("block_size", BLOCK),
        ("accuracy_level", 4), // rounds the sound to 8 bits, each moment by itself
    ];
    for (name, value) in options {
        let mut option = Vec::new();
        put_bytes(&mut option, 1, name.as_bytes());
        put_value(&mut option, 3, value as u64);
        put_value(&mut option, 20, 2); // a whole number
        put_bytes(&mut out, 5, &option);
    }
    put_bytes(&mut out, 7, b"com.microsoft");
    out
}

fn scales(weights: &str) -> String {
    format!("{weights}_scales")
}

/// The four steps that the new one replaces: round the sound, multiply, and scale back.
struct Old<'a> {
    input: &'a str,
    weights: &'a str,
    scale: &'a str,
    /// What counts as 0 in the weights.
    zero: &'a str,
    output: &'a str,
}

fn find<'a>(nodes: &[Node<'a>]) -> Vec<(usize, Vec<usize>, Old<'a>)> {
    let mut made_by = HashMap::new();
    let mut used_by: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, node) in nodes.iter().enumerate() {
        node.outputs.iter().for_each(|o| {
            made_by.insert(*o, i);
        });
        node.inputs
            .iter()
            .for_each(|o| used_by.entry(o).or_default().push(i));
    }
    let only_use = |name: &str| match used_by.get(name)?.as_slice() {
        [one] => Some(*one),
        _ => None,
    };
    let steps = nodes.iter().enumerate().filter_map(|(i, node)| {
        let [sound, weights, _, zero] = node.inputs[..] else {
            return None;
        };
        let round = &nodes[*made_by.get(sound)?];
        if node.kind != "MatMulInteger" || round.kind != "DynamicQuantizeLinear" {
            return None;
        }
        let cast = only_use(node.outputs[0])?;
        let back = only_use(nodes[cast].outputs[0])?;
        let other =
            |node: &Node<'a>, known: &str| node.inputs.iter().copied().find(|x| *x != known);
        let both = *made_by.get(other(&nodes[back], nodes[cast].outputs[0])?)?;
        let right = nodes[cast].kind == "Cast" && nodes[back].kind == "Mul";
        let scale = other(&nodes[both], round.outputs[1]).filter(|_| right)?;
        let old = Old {
            input: round.inputs[0],
            weights,
            scale,
            zero,
            output: nodes[back].outputs[0],
        };
        // The new step goes last, where its input is certainly known.
        Some((back, vec![i, cast, both], old))
    });
    steps.collect()
}

/// Turns (inputs, outputs) around, and gives every block of inputs its scale.
fn turn(weights: &Tensor, scale: &Tensor) -> Option<(Vec<u8>, Vec<u8>)> {
    let [inputs, outputs] = weights.shape[..] else {
        return None;
    };
    let scale = scale.raw.as_chunks::<4>().0;
    let right = weights.kind == INT8 && weights.raw.len() == inputs * outputs;
    if !right || scale.len() != outputs || inputs % BLOCK != 0 {
        return None;
    }
    let mut turned = vec![0; inputs * outputs];
    for (i, row) in weights.raw.chunks(outputs).enumerate() {
        for (o, &weight) in row.iter().enumerate() {
            turned[o * inputs + i] = weight ^ 128; // from -128...127 to 0...255
        }
    }
    let each = |s: &[u8; 4]| std::iter::repeat_n(*s, inputs / BLOCK).flatten();
    Some((turned, scale.iter().flat_map(each).collect()))
}

/// Writes `to` next to `from`, only when it is complete.
pub fn rewrite(from: &Path, to: &Path) -> Result<()> {
    let bytes = std::fs::read(from)?;
    let mut graph: &[u8] = &[];
    let mut head = Vec::new();
    for field in Fields(&bytes) {
        match field? {
            (7, Value::Bytes(found), _) => graph = found,
            (_, _, whole) => head.extend(whole),
        }
    }
    // The new step comes from Microsoft's own set.
    let mut set = Vec::new();
    put_bytes(&mut set, 1, b"com.microsoft");
    put_value(&mut set, 2, 1);
    put_bytes(&mut head, 8, &set);

    let mut nodes = Vec::new();
    let mut tensors = HashMap::new();
    for field in Fields(graph) {
        match field? {
            (1, Value::Bytes(node), _) => nodes.push(Node::read(node)?),
            (5, Value::Bytes(found), _) => {
                let found = Tensor::read(found)?;
                tensors.insert(found.name, found);
            }
            _ => {}
        }
    }
    let mut new_nodes = HashMap::new();
    let mut gone = HashSet::new();
    let mut new_weights: HashMap<&str, &str> = HashMap::new();
    let mut unused = HashSet::new();
    for (place, others, old) in find(&nodes) {
        let known = [old.weights, old.scale, old.zero].map(|name| tensors.get(name));
        let [Some(weights), Some(_), Some(zero)] = known else {
            continue;
        };
        if zero.raw.iter().any(|&x| x != 0) {
            return Err(damaged());
        }
        let [inputs, outputs] = weights.shape[..] else {
            continue;
        };
        let new = multiply(old.input, old.weights, old.output, (inputs, outputs));
        new_nodes.insert(place, new);
        gone.extend(others);
        new_weights.insert(old.weights, old.scale);
        unused.extend([old.scale, old.zero]);
    }
    if new_nodes.is_empty() {
        return Err(damaged());
    }

    let mut parts: Vec<(u64, Cow<[u8]>)> = Vec::new();
    let mut place = 0;
    for field in Fields(graph) {
        match field? {
            (1, Value::Bytes(node), _) => {
                if let Some(new) = new_nodes.remove(&place) {
                    parts.push((1, new.into()));
                } else if !gone.contains(&place) {
                    parts.push((1, node.into()));
                }
                place += 1;
            }
            (5, Value::Bytes(found), _) => {
                let old = Tensor::read(found)?;
                if unused.contains(old.name) {
                    continue;
                }
                let Some(scale) = new_weights.get(old.name) else {
                    parts.push((5, found.into()));
                    continue;
                };
                let (weights, each) = turn(&old, &tensors[scale]).ok_or_else(damaged)?;
                let (inputs, outputs) = (old.shape[0], old.shape[1]);
                let blocks = inputs / BLOCK;
                let shape = [outputs, blocks, BLOCK];
                parts.push((5, tensor(old.name, UINT8, &shape, &weights).into()));
                let name = scales(old.name);
                parts.push((5, tensor(&name, FLOAT, &[outputs * blocks], &each).into()));
            }
            (field, Value::Bytes(value), _) => parts.push((field, value.into())),
            (_, Value::Number(_), _) => return Err(damaged()),
        }
    }
    write(to, &head, &parts)
}

/// Writes a model: everything besides the graph, then the graph's parts.
pub(super) fn write(to: &Path, head: &[u8], parts: &[(u64, Cow<[u8]>)]) -> Result<()> {
    let start = |field: u64, size: usize| {
        let mut out = Vec::new();
        put_number(&mut out, field << 3 | 2);
        put_number(&mut out, size as u64);
        out
    };
    let size = parts
        .iter()
        .map(|(field, part)| start(*field, part.len()).len() + part.len())
        .sum();
    let unfinished = to.with_extension("part");
    let mut file = BufWriter::new(File::create(&unfinished)?);
    file.write_all(head)?;
    file.write_all(&start(7, size))?;
    for (field, part) in parts {
        file.write_all(&start(*field, part.len()))?;
        file.write_all(part)?;
    }
    file.into_inner()?.sync_all()?;
    std::fs::rename(unfinished, to)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::speech) fn node(kind: &str, inputs: &[&str], outputs: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        inputs
            .iter()
            .for_each(|x| put_bytes(&mut out, 1, x.as_bytes()));
        outputs
            .iter()
            .for_each(|x| put_bytes(&mut out, 2, x.as_bytes()));
        put_bytes(&mut out, 4, kind.as_bytes());
        out
    }

    /// 32 inputs and 2 outputs, multiplied the old way, with one step before and one after.
    fn old_model(zero: u8) -> Vec<u8> {
        let weights: Vec<u8> = (0..64).collect();
        let scale: Vec<u8> = [0.5f32, 0.25]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let mut graph = Vec::new();
        for step in [
            node("Relu", &["sound"], &["x"]),
            node("DynamicQuantizeLinear", &["x"], &["q", "s", "z"]),
            node("MatMulInteger", &["q", "w", "z", "w_zero"], &["i"]),
            node("Cast", &["i"], &["f"]),
            node("Mul", &["s", "w_scale"], &["both"]),
            node("Mul", &["f", "both"], &["y"]),
            node("Relu", &["y"], &["text"]),
        ] {
            put_bytes(&mut graph, 1, &step);
        }
        for part in [
            tensor("w", INT8, &[32, 2], &weights),
            tensor("w_scale", FLOAT, &[2], &scale),
            tensor("w_zero", INT8, &[2], &[0, zero]),
        ] {
            put_bytes(&mut graph, 5, &part);
        }
        let mut model = Vec::new();
        put_value(&mut model, 1, 8);
        put_bytes(&mut model, 7, &graph);
        model
    }

    fn rewritten(model: &[u8]) -> Result<Vec<u8>> {
        let folder = tempfile::tempdir()?;
        let (from, to) = (folder.path().join("a.onnx"), folder.path().join("b.onnx"));
        std::fs::write(&from, model)?;
        rewrite(&from, &to)?;
        assert!(!to.with_extension("part").exists());
        std::fs::read(to)
    }

    #[test]
    fn replaces_only_the_four_old_steps() {
        let new = rewritten(&old_model(0)).unwrap();
        let graph = Fields(&new).find_map(|field| match field.unwrap() {
            (7, Value::Bytes(graph), _) => Some(graph),
            _ => None,
        });
        let (mut kinds, mut tensors) = (vec![], HashMap::new());
        for field in Fields(graph.unwrap()) {
            match field.unwrap() {
                (1, Value::Bytes(bytes), _) => {
                    let node = Node::read(bytes).unwrap();
                    if node.kind == "MatMulNBits" {
                        assert_eq!(node.inputs, ["x", "w", "w_scales"]);
                        assert_eq!(node.outputs, ["y"]);
                    }
                    kinds.push(node.kind);
                }
                (5, Value::Bytes(bytes), _) => {
                    let found = Tensor::read(bytes).unwrap();
                    tensors.insert(found.name, found);
                }
                _ => {}
            }
        }
        // The step that rounds the sound stays unless nothing uses it, and ONNX Runtime drops it.
        kinds.retain(|kind| *kind != "DynamicQuantizeLinear");
        assert_eq!(kinds, ["Relu", "MatMulNBits", "Relu"]);
        assert_eq!(tensors.len(), 2);
        let weights = &tensors["w"];
        assert_eq!(weights.shape, [2, 1, 32]);
        // Output 0 takes the even weights, output 1 the odd ones, and 0 is now 128.
        assert_eq!(weights.raw[..3], [128, 130, 132]);
        assert_eq!(weights.raw[32..35], [129, 131, 133]);
        assert_eq!(tensors["w_scales"].raw[..4], 0.5f32.to_le_bytes());
    }

    #[test]
    fn refuses_a_model_it_does_not_know() {
        assert!(rewritten(&old_model(3)).is_err());
        assert!(rewritten(b"not a model").is_err());
        assert!(rewritten(&[]).is_err());
    }
}
