//! Speakers or headphones?

use crate::Output;

/// Some of these call themselves headsets (REC-20).
const SPEAKERPHONES: [&str; 9] = [
    "speaker",
    "poly sync",
    "powerconf",
    "jbl charge",
    "jbl flip",
    "jbl clip",
    "jbl go",
    "soundlink",
    "officecore",
];
const HEADPHONES: [&str; 16] = [
    "headphone",
    "headset",
    "airpods",
    "earbuds",
    "earphone",
    "buds",
    "beats",
    "wh-1000",
    "wf-1000",
    "wh-ch",
    "quietcomfort",
    "bose qc",
    "momentum",
    "rockerz",
    "airdopes",
    "hands-free",
];

/// Windows' own words for the device's shape.
pub const SPEAKERS: u32 = 1;
pub const HEADPHONES_SHAPE: u32 = 3;
pub const HEADSET: u32 = 5;

/// `name` is what Windows shows, such as "Headphones (Rockerz 255)".
pub fn classify(shape: u32, name: &str) -> Output {
    let name = name.to_lowercase();
    let is = |list: &[&str]| list.iter().any(|x| name.contains(x));
    // The part in brackets is the device's own name. Windows' word before it may be wrong.
    let own = name
        .split_once('(')
        .map_or(name.as_str(), |(_, rest)| rest)
        .to_string();
    if SPEAKERPHONES.iter().any(|x| own.contains(x)) {
        return Output::Speakers;
    }
    match shape {
        HEADPHONES_SHAPE | HEADSET => Output::Headphones,
        _ if is(&HEADPHONES) => Output::Headphones,
        SPEAKERS => Output::Speakers,
        _ => Output::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_common_devices() {
        for (shape, name, output) in [
            (SPEAKERS, "Speakers (Realtek(R) Audio)", Output::Speakers),
            (
                HEADPHONES_SHAPE,
                "Headphones (Realtek(R) Audio)",
                Output::Headphones,
            ),
            (HEADSET, "Headset (WH-1000XM5)", Output::Headphones),
            (SPEAKERS, "Speakers (Rockerz 255 Pro)", Output::Headphones),
            (
                HEADPHONES_SHAPE,
                "Headphones (JBL Flip 6)",
                Output::Speakers,
            ),
            (HEADSET, "Headset (PowerConf S3)", Output::Speakers),
            (
                9,
                "LG Monitor (NVIDIA High Definition Audio)",
                Output::Unknown,
            ),
        ] {
            assert_eq!(classify(shape, name), output, "{name}");
        }
    }
}
