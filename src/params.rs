//! Описание всех инструментов и эффектов: какие у них ручки, что они значат и какие есть пресеты.
//! Интерфейс и автоматизация строятся из этих таблиц сами.
use serde::{Deserialize, Serialize};

use crate::lang::tr;

#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    /// 0..1, показывается в процентах.
    Pct,
    /// Герцы, логарифмическая шкала.
    Hz,
    /// Секунды, логарифмическая шкала.
    Sec,
    /// Полутоны, целые числа.
    Semi,
    /// Децибелы.
    Db,
    /// Обычное число.
    Num,
    /// Целое число.
    Int,
    /// Выбор из списка.
    Choice(&'static [&'static str]),
}

pub struct PDef {
    pub group: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
    pub min: f32,
    pub max: f32,
    pub def: f32,
    pub unit: Unit,
}

impl PDef {
    fn is_log(&self) -> bool {
        matches!(self.unit, Unit::Hz | Unit::Sec) && self.min > 0.0
    }
    pub fn norm(&self, v: f32) -> f32 {
        let n = if self.is_log() {
            (v.max(self.min) / self.min).ln() / (self.max / self.min).ln()
        } else {
            (v - self.min) / (self.max - self.min)
        };
        n.clamp(0.0, 1.0)
    }
    pub fn denorm(&self, n: f32) -> f32 {
        let n = n.clamp(0.0, 1.0);
        let v = if self.is_log() {
            self.min * (self.max / self.min).powf(n)
        } else {
            self.min + (self.max - self.min) * n
        };
        match self.unit {
            Unit::Semi | Unit::Int | Unit::Choice(_) => v.round(),
            _ => v,
        }
    }
    pub fn show(&self, v: f32) -> String {
        match self.unit {
            Unit::Pct => format!("{:.0}%", v * 100.0),
            Unit::Hz if v >= 1000.0 => format!("{:.1} {}", v / 1000.0, tr("kHz")),
            Unit::Hz if v < 20.0 => format!("{v:.1} {}", tr("Hz")),
            Unit::Hz => format!("{v:.0} {}", tr("Hz")),
            Unit::Sec if v < 1.0 => format!("{:.0} {}", v * 1000.0, tr("ms")),
            Unit::Sec => format!("{v:.1} {}", tr("s")),
            Unit::Semi => format!("{v:+.0} {}", tr("st")),
            Unit::Db => format!("{v:+.1} {}", tr("dB")),
            Unit::Num => format!("{v:.2}"),
            Unit::Int => format!("{v:.0}"),
            Unit::Choice(c) => tr(c.get(v.round().max(0.0) as usize).copied().unwrap_or("?")).into(),
        }
    }
}

const fn d(
    group: &'static str,
    name: &'static str,
    min: f32,
    max: f32,
    def: f32,
    unit: Unit,
    hint: &'static str,
) -> PDef {
    PDef { group, name, hint, min, max, def, unit }
}

use Unit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum InstKind {
    /// Живой инструмент из записей.
    Real,
    Drum,
    Wave,
    Fm,
    Piano,
    Pluck,
    Sub,
    /// Ковбелл драм-машины, играющий по нотам.
    Bell,
    Organ,
    Choir,
    Sampler,
    /// Чужой инструмент VST3.
    Plugin,
}

pub const DRUMS: [&str; 20] = [
    "Kick", "Snare", "Clap", "Hi-hat", "Open hat", "Tom", "Conga", "Rimshot", "Shaker", "Cowbell", "Crash", "Ride", "Tambourine", "Bongo",
    "Claves", "Triangle", "Woodblock", "Guiro", "Low tom", "Cajon",
];
/// Порядок в списках: установка, потом перкуссия.
pub const DRUM_ORDER: [usize; 20] = [0, 1, 7, 2, 3, 4, 11, 10, 5, 18, 8, 12, 6, 13, 19, 9, 14, 16, 17, 15];
pub const KITS: [&str; 3] = ["Studio", "Pop", "Machine"];

const WAVES: [&str; 4] = ["Saw", "Square", "Triangle", "Sine"];
const WAVES_OFF: [&str; 5] = ["Off", "Saw", "Square", "Triangle", "Sine"];

const G_SND: &str = "Source";
const G_FLT: &str = "Filter";
const G_ENV: &str = "Envelope";
const G_MOV: &str = "Motion and output";

static REAL_D: [PDef; 9] = [
    d(G_SND, "Tone", 0.0, 1.0, 0.5, Pct, "From dull to bright, the middle is the recording as it is"),
    d(G_SND, "Dynamics", 0.0, 1.0, 0.5, Pct, "How much softer the quiet notes are"),
    d(G_SND, "Ensemble", 0.0, 1.0, 0.0, Pct, "Adds a second player, slightly out of tune with the first"),
    d(G_MOV, "Vibrato", 0.0, 1.0, 0.0, Pct, "Pitch wavers, like a singer"),
    d(G_ENV, "Attack", 0.001, 3.0, 0.001, Sec, "How smoothly the note fades in"),
    d(G_ENV, "Release", 0.02, 6.0, 0.3, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Width", 0.0, 2.0, 1.0, Num, "0 is mono, 1 is unchanged, 2 is very wide"),
    d(G_SND, "Transpose", -24.0, 24.0, 0.0, Semi, "Moves the notes up or down in semitones"),
    d(G_MOV, "Level", 0.0, 1.0, 0.75, Pct, "Output level of the instrument"),
];

static DRUM_D: [PDef; 6] = [
    d(G_SND, "Type", 0.0, 19.0, 0.0, Choice(&DRUMS), "Which drum plays"),
    d(G_SND, "Pitch", -12.0, 12.0, 0.0, Semi, "Moves the drum higher or lower"),
    d(G_SND, "Length", 0.2, 3.0, 1.0, Num, "From a short click to a long tail"),
    d(G_SND, "Tone", 0.0, 1.0, 0.5, Pct, "From dull to bright"),
    d(G_SND, "Punch", 0.0, 1.0, 0.2, Pct, "Makes the hit thicker and louder"),
    d(G_SND, "Kit", 0.0, 2.0, 1.0, Choice(&KITS), "Studio is a natural recording, Pop is tight and dry, Machine is a drum synthesizer"),
];

static WAVE_D: [PDef; 19] = [
    d(G_SND, "Wave", 0.0, 3.0, 0.0, Choice(&WAVES), "Basic character: a saw is bright, a sine is soft"),
    d(G_SND, "Wave 2", 0.0, 4.0, 0.0, Choice(&WAVES_OFF), "A second wave on top of the first"),
    d(G_SND, "Pitch 2", -24.0, 24.0, 0.0, Semi, "Shifts the second wave in semitones, 12 is one octave"),
    d(G_SND, "Unison", 1.0, 7.0, 1.0, Int, "How many copies play at once, more sounds wider"),
    d(G_SND, "Detune", 0.0, 1.0, 0.25, Pct, "How far the copies drift apart in pitch"),
    d(G_SND, "Sub", 0.0, 1.0, 0.0, Pct, "Adds a bass wave one octave below"),
    d(G_SND, "Noise", 0.0, 1.0, 0.0, Pct, "Mixes in a hiss, close to wind"),
    d(G_FLT, "Cutoff", 40.0, 18000.0, 6000.0, Hz, "The main control: left is dark, right is bright"),
    d(G_FLT, "Resonance", 0.0, 1.0, 0.15, Pct, "Emphasises the cutoff point, high values sound acid"),
    d(G_FLT, "Env amount", 0.0, 1.0, 0.2, Pct, "Each note starts bright and then darkens"),
    d(G_FLT, "Env decay", 0.02, 3.0, 0.25, Sec, "How fast the note darkens"),
    d(G_ENV, "Attack", 0.001, 4.0, 0.005, Sec, "How smoothly the note fades in"),
    d(G_ENV, "Decay", 0.01, 5.0, 0.3, Sec, "How fast the sound drops after the start"),
    d(G_ENV, "Sustain", 0.0, 1.0, 0.7, Pct, "Level while the key is held"),
    d(G_ENV, "Release", 0.005, 6.0, 0.2, Sec, "How long it rings after the key is released"),
    d(G_MOV, "LFO rate", 0.05, 20.0, 5.0, Hz, "Speed of the vibrato and the filter sweep"),
    d(G_MOV, "Vibrato", 0.0, 1.0, 0.0, Pct, "Pitch wavers, like a singer"),
    d(G_MOV, "Sweep", 0.0, 1.0, 0.0, Pct, "The filter opens and closes on its own"),
    d(G_MOV, "Level", 0.0, 1.0, 0.7, Pct, "Output level of the instrument"),
];

static FM_D: [PDef; 11] = [
    d(G_SND, "Ratio", 0.5, 14.0, 2.0, Num, "Whole numbers sound clean, fractions sound metallic"),
    d(G_SND, "Depth", 0.0, 1.0, 0.35, Pct, "How complex and metallic the sound is"),
    d(G_SND, "Depth decay", 0.02, 6.0, 0.6, Sec, "How fast the metallic part fades"),
    d(G_SND, "Feedback", 0.0, 1.0, 0.0, Pct, "Adds roughness"),
    d(G_SND, "Tine", 0.0, 1.0, 0.25, Pct, "A bright strike at the start of the note"),
    d(G_ENV, "Attack", 0.001, 3.0, 0.002, Sec, "How smoothly the note fades in"),
    d(G_ENV, "Decay", 0.05, 10.0, 2.0, Sec, "How fast the sound drops after the start"),
    d(G_ENV, "Sustain", 0.0, 1.0, 0.0, Pct, "Level while the key is held"),
    d(G_ENV, "Release", 0.01, 6.0, 0.5, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Auto pan", 0.0, 1.0, 0.0, Pct, "The sound moves between left and right"),
    d(G_MOV, "Level", 0.0, 1.0, 0.7, Pct, "Output level of the instrument"),
];

static PIANO_D: [PDef; 6] = [
    d(G_SND, "Tone", 0.0, 1.0, 0.5, Pct, "From dull to bright"),
    d(G_SND, "Hammer", 0.0, 1.0, 0.3, Pct, "How clearly the key strike is heard"),
    d(G_SND, "Detune", 0.0, 1.0, 0.12, Pct, "An old, slightly out of tune piano, suits lo-fi"),
    d(G_ENV, "Length", 0.2, 3.0, 1.0, Num, "How long the strings ring"),
    d(G_ENV, "Release", 0.03, 5.0, 0.25, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Level", 0.0, 1.0, 0.75, Pct, "Output level of the instrument"),
];

static PLUCK_D: [PDef; 6] = [
    d(G_SND, "Tone", 0.0, 1.0, 0.6, Pct, "From nylon to steel"),
    d(G_SND, "Position", 0.02, 0.5, 0.15, Num, "Where the string is plucked: thin at the edge, round in the middle"),
    d(G_SND, "Body", 0.0, 1.0, 0.4, Pct, "Warm resonance of the wooden body"),
    d(G_ENV, "Decay", 0.1, 8.0, 2.5, Sec, "How long the strings ring"),
    d(G_ENV, "Release", 0.02, 4.0, 0.2, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Level", 0.0, 1.0, 0.75, Pct, "Output level of the instrument"),
];

static SUB_D: [PDef; 7] = [
    d(G_SND, "Punch", 0.0, 1.0, 0.4, Pct, "A hit at the start of each note"),
    d(G_SND, "Drive", 0.0, 1.0, 0.3, Pct, "Makes the bass audible on small speakers"),
    d(G_SND, "Cutoff", 60.0, 8000.0, 1200.0, Hz, "The main control: left is dark, right is bright"),
    d(G_MOV, "Glide", 0.005, 0.5, 0.06, Sec, "Touching notes slide from one to the next"),
    d(G_ENV, "Decay", 0.05, 6.0, 1.6, Sec, "How long the bass rings"),
    d(G_ENV, "Release", 0.01, 2.0, 0.08, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Level", 0.0, 1.0, 0.8, Pct, "Output level of the instrument"),
];

static BELL_D: [PDef; 8] = [
    d(G_SND, "Tone", 0.0, 1.0, 0.45, Pct, "Left is dull, right is ringing"),
    d(G_SND, "Second tone", 0.0, 1.0, 0.8, Pct, "The clashing upper note that makes it a cowbell"),
    d(G_SND, "Drive", 0.0, 1.0, 0.35, Pct, "Adds dirt and loudness"),
    d(G_MOV, "Drop", 0.0, 1.0, 0.0, Pct, "The note starts higher and falls into place"),
    d(G_ENV, "Decay", 0.05, 4.0, 0.55, Sec, "How long the bell rings"),
    d(G_ENV, "Release", 0.02, 2.0, 0.25, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Width", 0.0, 1.0, 0.25, Pct, "Spreads the sound between left and right"),
    d(G_MOV, "Level", 0.0, 1.0, 0.7, Pct, "Output level of the instrument"),
];

static ORGAN_D: [PDef; 9] = [
    d("Drawbars", "16′", 0.0, 1.0, 0.8, Pct, "One octave below the note"),
    d("Drawbars", "5⅓′", 0.0, 1.0, 0.5, Pct, "A fifth, adds thickness"),
    d("Drawbars", "8′", 0.0, 1.0, 1.0, Pct, "The note itself"),
    d("Drawbars", "4′", 0.0, 1.0, 0.4, Pct, "One octave above the note"),
    d("Drawbars", "2′", 0.0, 1.0, 0.2, Pct, "The bright upper pipes"),
    d("Drawbars", "Key click", 0.0, 1.0, 0.3, Pct, "A click at the start, as on old organs"),
    d(G_MOV, "Rotary", 0.0, 1.0, 0.4, Pct, "The sound spins, as from a rotating speaker"),
    d(G_MOV, "Rate", 0.3, 9.0, 5.5, Hz, "Speed of the movement"),
    d(G_MOV, "Level", 0.0, 1.0, 0.6, Pct, "Output level of the instrument"),
];

static CHOIR_D: [PDef; 7] = [
    d(G_SND, "Vowel", 0.0, 4.0, 0.0, Num, "Moves smoothly between ah, eh, ee, oh and oo"),
    d(G_SND, "Breath", 0.0, 1.0, 0.25, Pct, "How much breath is heard"),
    d(G_SND, "Voices", 0.0, 1.0, 0.5, Pct, "From one singer to a full choir"),
    d(G_MOV, "Vibrato", 0.0, 1.0, 0.35, Pct, "Pitch wavers, like a singer"),
    d(G_ENV, "Attack", 0.005, 4.0, 0.25, Sec, "How smoothly the note fades in"),
    d(G_ENV, "Release", 0.02, 6.0, 0.6, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Level", 0.0, 1.0, 0.7, Pct, "Output level of the instrument"),
];

static SAMPLER_D: [PDef; 10] = [
    d(G_SND, "Mode", 0.0, 2.0, 0.0, Choice(&["One shot", "Hold", "Loop"]), "Play the whole file, only while the note is held, or repeat"),
    d(G_SND, "Root note", 24.0, 96.0, 60.0, Int, "The note at which the file plays unchanged, 60 is C4"),
    d(G_SND, "Fine tune", -12.0, 12.0, 0.0, Num, "Exact pitch in semitones"),
    d(G_SND, "Start", 0.0, 0.99, 0.0, Pct, "Where playback begins"),
    d(G_SND, "End", 0.01, 1.0, 1.0, Pct, "Where playback stops"),
    d(G_SND, "Reverse", 0.0, 1.0, 0.0, Choice(&["Off", "On"]), "Plays the file backwards"),
    d(G_FLT, "Cutoff", 60.0, 20000.0, 20000.0, Hz, "The main control: left is dark, right is bright"),
    d(G_ENV, "Attack", 0.001, 3.0, 0.002, Sec, "How smoothly the note fades in"),
    d(G_ENV, "Release", 0.005, 5.0, 0.05, Sec, "How long it rings after the key is released"),
    d(G_MOV, "Level", 0.0, 1.0, 0.8, Pct, "Output level of the instrument"),
];
impl InstKind {
    pub const ALL: [InstKind; 11] = [
        InstKind::Real,
        InstKind::Drum,
        InstKind::Wave,
        InstKind::Piano,
        InstKind::Fm,
        InstKind::Pluck,
        InstKind::Sub,
        InstKind::Bell,
        InstKind::Organ,
        InstKind::Choir,
        InstKind::Sampler,
    ];
    pub fn defs(self) -> &'static [PDef] {
        match self {
            InstKind::Real => &REAL_D,
            InstKind::Drum => &DRUM_D,
            InstKind::Wave => &WAVE_D,
            InstKind::Fm => &FM_D,
            InstKind::Piano => &PIANO_D,
            InstKind::Pluck => &PLUCK_D,
            InstKind::Sub => &SUB_D,
            InstKind::Bell => &BELL_D,
            InstKind::Organ => &ORGAN_D,
            InstKind::Choir => &CHOIR_D,
            InstKind::Sampler => &SAMPLER_D,
            InstKind::Plugin => &[],
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            InstKind::Real => "Live instrument",
            InstKind::Drum => "Drum",
            InstKind::Wave => "Synth",
            InstKind::Fm => "FM keys",
            InstKind::Piano => "Digital piano",
            InstKind::Pluck => "Digital strings",
            InstKind::Sub => "808 bass",
            InstKind::Bell => "Melodic cowbell",
            InstKind::Organ => "Digital organ",
            InstKind::Choir => "Digital choir",
            InstKind::Sampler => "Sampler",
            InstKind::Plugin => "Plugin",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            InstKind::Real => "Recordings of real instruments",
            InstKind::Drum => "20 drums, cymbals and percussion",
            InstKind::Wave => "Leads, pads, plucks, basses and effects",
            InstKind::Fm => "Electric piano, bells, music box",
            InstKind::Piano => "Piano built from pure tones",
            InstKind::Pluck => "Guitar, harp, bass guitar",
            InstKind::Sub => "Deep bass with glide",
            InstKind::Bell => "A drum machine cowbell that plays notes, the sound of phonk",
            InstKind::Organ => "Organ with a rotating speaker",
            InstKind::Choir => "Singing voices: ah, eh, ee, oh, oo",
            InstKind::Sampler => "Your own sound file or a microphone recording",
            InstKind::Plugin => "VST3 instruments installed on this computer",
        }
    }

    /// Пресеты: имя и изменения относительно значений по умолчанию (номер ручки, значение).
    pub fn presets(self) -> &'static [(&'static str, &'static [(usize, f32)])] {
        match self {
            InstKind::Real => &[],
            InstKind::Drum => &[
                ("Soft kick", &[(0, 0.0), (3, 0.25), (4, 0.1), (5, 2.0)]),
                ("Tight kick", &[(0, 0.0), (2, 0.8), (3, 0.7), (4, 0.6), (5, 2.0)]),
                ("Long kick", &[(0, 0.0), (1, -3.0), (2, 2.2), (4, 0.4), (5, 2.0)]),
                ("Dry snare", &[(0, 1.0), (1, 3.0), (2, 0.5), (3, 0.7), (5, 2.0)]),
            ],
            InstKind::Wave => &[
                ("Bright lead", &[(1, 2.0), (3, 3.0), (4, 0.2), (7, 5000.0), (16, 0.12)]),
                ("Soft lead", &[(0, 2.0), (1, 4.0), (7, 3000.0), (11, 0.03), (14, 0.35), (16, 0.18)]),
                ("Supersaw", &[(3, 7.0), (4, 0.42), (5, 0.3), (7, 11000.0), (14, 0.45)]),
                ("Warm pad", &[(3, 5.0), (4, 0.35), (7, 1300.0), (8, 0.05), (9, 0.05), (11, 0.9), (13, 0.9), (14, 1.6), (15, 0.25), (17, 0.2)]),
                ("Frost pad", &[(0, 1.0), (1, 1.0), (2, 12.0), (3, 7.0), (4, 0.3), (6, 0.08), (7, 3800.0), (11, 1.2), (13, 0.85), (14, 2.4), (15, 0.15), (17, 0.3)]),
                ("Pluck", &[(3, 3.0), (4, 0.2), (7, 500.0), (8, 0.25), (9, 0.75), (10, 0.16), (12, 0.28), (13, 0.0), (14, 0.25)]),
                ("Glass pluck", &[(0, 3.0), (1, 3.0), (2, 12.0), (7, 2500.0), (9, 0.5), (10, 0.1), (12, 0.35), (13, 0.0), (14, 0.5)]),
                ("Acid", &[(7, 260.0), (8, 0.82), (9, 0.62), (10, 0.2), (12, 0.4), (13, 0.4), (14, 0.06)]),
                ("Saw bass", &[(1, 2.0), (2, -12.0), (5, 0.6), (7, 700.0), (9, 0.35), (10, 0.18), (13, 0.75), (14, 0.08)]),
                ("Wobble bass", &[(1, 2.0), (3, 3.0), (4, 0.25), (5, 0.7), (7, 420.0), (8, 0.4), (13, 1.0), (14, 0.08), (15, 4.0), (17, 0.75)]),
                ("Chiptune", &[(0, 1.0), (7, 14000.0), (8, 0.0), (9, 0.0), (13, 0.6), (14, 0.05)]),
                ("String ensemble", &[(3, 5.0), (4, 0.22), (7, 3200.0), (9, 0.05), (11, 0.22), (13, 0.9), (14, 0.5), (15, 5.2), (16, 0.14)]),
                ("Brass", &[(3, 3.0), (4, 0.15), (7, 900.0), (9, 0.5), (10, 0.5), (11, 0.04), (13, 0.85), (14, 0.15)]),
                ("Riser", &[(3, 7.0), (4, 0.6), (6, 0.5), (7, 1200.0), (8, 0.4), (11, 3.5), (13, 1.0), (14, 0.4)]),
            ],
            InstKind::Fm => &[
                ("FM piano", &[(0, 1.0), (1, 0.22), (2, 0.9), (4, 0.35), (9, 0.35)]),
                ("Bells", &[(0, 3.5), (1, 0.4), (2, 1.8), (6, 4.0), (8, 2.0)]),
                ("Music box", &[(0, 4.0), (1, 0.18), (2, 0.25), (6, 1.4), (8, 0.9)]),
                ("Marimba", &[(0, 4.0), (1, 0.12), (2, 0.05), (4, 0.4), (6, 0.45), (8, 0.3)]),
                ("Metal", &[(0, 7.3), (1, 0.75), (2, 0.8), (3, 0.3)]),
                ("Gritty bass", &[(0, 1.0), (1, 0.55), (2, 0.2), (3, 0.4), (4, 0.0), (6, 1.2), (7, 0.5), (8, 0.1)]),
            ],
            InstKind::Piano => &[
                ("Digital grand", &[(0, 0.6)]),
                ("Soft digital piano", &[(0, 0.2), (1, 0.15), (4, 0.4)]),
                ("Detuned piano", &[(0, 0.65), (1, 0.6), (2, 0.6)]),
                ("Sleepy piano", &[(0, 0.12), (1, 0.45), (2, 0.3), (4, 0.9)]),
            ],
            InstKind::Pluck => &[
                ("Guitar", &[]),
                ("Steel strings", &[(0, 0.9), (1, 0.1), (3, 4.0)]),
                ("Harp", &[(0, 0.45), (1, 0.4), (2, 0.2), (3, 4.5), (4, 1.5)]),
                ("Bass guitar", &[(0, 0.35), (1, 0.22), (2, 0.6), (3, 3.0)]),
                ("Pizzicato", &[(0, 0.4), (1, 0.3), (2, 0.7), (3, 0.35), (4, 0.08)]),
            ],
            InstKind::Sub => &[
                ("Deep sub", &[(1, 0.1), (2, 500.0)]),
                ("Classic 808", &[(0, 0.55), (1, 0.5), (4, 2.4)]),
                ("Hard 808", &[(0, 0.7), (1, 0.95), (2, 4000.0), (4, 2.0)]),
                ("Short bass", &[(0, 0.5), (4, 0.35)]),
            ],
            InstKind::Bell => &[
                ("Phonk cowbell", &[]),
                ("Dirty cowbell", &[(0, 0.6), (2, 0.85), (4, 0.7), (6, 0.4), (7, 0.62)]),
                ("Soft cowbell", &[(0, 0.15), (1, 0.45), (2, 0.05), (4, 0.4)]),
                ("Long cowbell", &[(0, 0.55), (4, 1.8), (5, 0.8), (6, 0.5)]),
                ("Falling cowbell", &[(2, 0.5), (3, 0.6), (4, 0.6)]),
            ],
            InstKind::Organ => &[
                ("Jazz organ", &[]),
                ("Church organ", &[(1, 0.2), (3, 0.8), (4, 0.7), (5, 0.0), (6, 0.1), (7, 0.8)]),
                ("House organ", &[(0, 0.2), (1, 0.0), (3, 0.7), (4, 0.0), (5, 0.8), (6, 0.0)]),
            ],
            InstKind::Choir => &[
                ("Ah choir", &[]),
                ("Soft ooh", &[(0, 4.0), (1, 0.35), (4, 0.6), (5, 1.2)]),
                ("Cathedral", &[(0, 3.0), (2, 1.0), (4, 0.5), (5, 2.5)]),
                ("Solo voice", &[(2, 0.0), (3, 0.6), (4, 0.08), (5, 0.25)]),
            ],
            InstKind::Sampler | InstKind::Plugin => &[],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum FxKind {
    Eq,
    Comp,
    Drive,
    Filter,
    Chorus,
    Phaser,
    Echo,
    Reverb,
    Lofi,
    Pump,
    Width,
    Tune,
    /// Чужой эффект VST3.
    Plugin,
}

const FX: &str = "";
pub const RATES: [&str; 7] = ["1/2", "1/4", "1/4 dotted", "1/8", "1/8 dotted", "1/8 triplet", "1/16"];
/// Длины из RATES в тиках.
pub const RATE_TICKS: [f64; 7] = [192.0, 96.0, 144.0, 48.0, 72.0, 32.0, 24.0];

static EQ_D: [PDef; 5] = [
    d(FX, "Low cut", 20.0, 800.0, 20.0, Hz, "Removes rumble. About 100 Hz suits everything except bass and kick"),
    d(FX, "Low", -18.0, 18.0, 0.0, Db, "Level of the bass range"),
    d(FX, "Mid", -18.0, 18.0, 0.0, Db, "Level of the middle range, where the voice sits"),
    d(FX, "Mid freq", 200.0, 6000.0, 1000.0, Hz, "Which middle frequency to change"),
    d(FX, "High", -18.0, 18.0, 0.0, Db, "Level of the high range: cymbals and air"),
];
static COMP_D: [PDef; 5] = [
    d(FX, "Threshold", -48.0, 0.0, -18.0, Db, "Sound above this level is turned down"),
    d(FX, "Ratio", 1.0, 20.0, 4.0, Num, "How strongly it is turned down"),
    d(FX, "Attack", 0.0005, 0.2, 0.01, Sec, "Short reacts at once, long lets the hit through"),
    d(FX, "Release", 0.02, 1.5, 0.15, Sec, "How fast the level comes back"),
    d(FX, "Gain", 0.0, 24.0, 4.0, Db, "Raises the level after compression"),
];
static DRIVE_D: [PDef; 4] = [
    d(FX, "Type", 0.0, 2.0, 0.0, Choice(&["Tube", "Hard clip", "Fold"]), "Character of the distortion"),
    d(FX, "Amount", 0.0, 1.0, 0.35, Pct, "How strong the distortion is"),
    d(FX, "Tone", 300.0, 18000.0, 9000.0, Hz, "Removes harsh highs"),
    d(FX, "Mix", 0.0, 1.0, 1.0, Pct, "How much of the effect is added"),
];
static FILTER_D: [PDef; 5] = [
    d(FX, "Type", 0.0, 2.0, 0.0, Choice(&["Low pass", "High pass", "Band pass"]), "Low pass removes highs, high pass removes lows, band pass sounds like a phone"),
    d(FX, "Cutoff", 40.0, 18000.0, 1500.0, Hz, "Sweep it during playback to build tension"),
    d(FX, "Resonance", 0.0, 1.0, 0.2, Pct, "Emphasises the cutoff point, high values sound acid"),
    d(FX, "Sweep", 0.0, 1.0, 0.0, Pct, "The filter opens and closes on its own"),
    d(FX, "Rate", 0.0, 6.0, 1.0, Choice(&RATES), "Speed of the movement"),
];
static CHORUS_D: [PDef; 3] = [
    d(FX, "Rate", 0.05, 8.0, 0.6, Hz, "Speed of the movement"),
    d(FX, "Depth", 0.0, 1.0, 0.45, Pct, "Range of the movement"),
    d(FX, "Mix", 0.0, 1.0, 0.5, Pct, "How much of the effect is added"),
];
static PHASER_D: [PDef; 4] = [
    d(FX, "Rate", 0.05, 8.0, 0.35, Hz, "Speed of the movement"),
    d(FX, "Depth", 0.0, 1.0, 0.8, Pct, "Range of the movement"),
    d(FX, "Feedback", 0.0, 0.95, 0.5, Pct, "Makes the effect sharper"),
    d(FX, "Mix", 0.0, 1.0, 0.5, Pct, "How much of the effect is added"),
];
static ECHO_D: [PDef; 5] = [
    d(FX, "Time", 0.0, 6.0, 4.0, Choice(&RATES), "Gap between repeats, always in time with the track"),
    d(FX, "Repeats", 0.0, 0.95, 0.4, Pct, "How many times it repeats"),
    d(FX, "Tone", 300.0, 16000.0, 4500.0, Hz, "Each repeat gets darker"),
    d(FX, "Ping-pong", 0.0, 1.0, 1.0, Pct, "Repeats jump between left and right"),
    d(FX, "Mix", 0.0, 1.0, 0.25, Pct, "How much of the effect is added"),
];
static REVERB_D: [PDef; 5] = [
    d(FX, "Size", 0.1, 1.0, 0.6, Pct, "From a small room to a cathedral"),
    d(FX, "Decay", 0.2, 15.0, 2.2, Sec, "How long the reflections last"),
    d(FX, "Damping", 0.0, 1.0, 0.45, Pct, "How soft the walls are"),
    d(FX, "Pre-delay", 0.001, 0.2, 0.012, Sec, "A short gap before the reflections keeps the sound clear"),
    d(FX, "Mix", 0.0, 1.0, 0.25, Pct, "How much of the effect is added"),
];
static LOFI_D: [PDef; 5] = [
    d(FX, "Bits", 3.0, 16.0, 10.0, Num, "Lower is rougher, like an old game console"),
    d(FX, "Sample rate", 1000.0, 48000.0, 16000.0, Hz, "Lower sounds like an old phone"),
    d(FX, "Tape wobble", 0.0, 1.0, 0.25, Pct, "Pitch drifts, as on a worn cassette"),
    d(FX, "Crackle", 0.0, 1.0, 0.1, Pct, "Vinyl record crackle"),
    d(FX, "Mix", 0.0, 1.0, 1.0, Pct, "How much of the effect is added"),
];
static PUMP_D: [PDef; 3] = [
    d(FX, "Depth", 0.0, 1.0, 0.7, Pct, "Range of the movement"),
    d(FX, "Rate", 0.0, 6.0, 1.0, Choice(&RATES), "Speed of the movement"),
    d(FX, "Curve", 0.3, 4.0, 1.4, Num, "How quickly the level returns"),
];
static WIDTH_D: [PDef; 2] = [
    d(FX, "Width", 0.0, 2.0, 1.4, Num, "0 is mono, 1 is unchanged, 2 is very wide"),
    d(FX, "Mono below", 20.0, 400.0, 120.0, Hz, "Keeps the bass in the centre below this frequency"),
];
static TUNE_D: [PDef; 3] = [
    d(FX, "Speed", 0.001, 0.4, 0.02, Sec, "Short gives the robotic effect, long stays natural"),
    d(FX, "Transpose", -12.0, 12.0, 0.0, Semi, "Moves the voice up or down"),
    d(FX, "Mix", 0.0, 1.0, 1.0, Pct, "How much of the effect is added"),
];
/// Номера настроек канала в таблице `CHANNEL`.
pub mod ch {
    pub const TUNE: usize = 0;
    pub const CENTS: usize = 1;
    pub const VOICES: usize = 2;
    pub const GATE: usize = 3;
    pub const SHIFT: usize = 4;
    pub const SWING: usize = 5;
    pub const ARP: usize = 6;
    pub const ARP_RATE: usize = 7;
    pub const ARP_OCT: usize = 8;
    pub const ARP_GATE: usize = 9;
    pub const WIDTH: usize = 10;
    pub const PHASE: usize = 11;
    pub const SEND: usize = 12;
    pub const DUCK: usize = 14;
    pub const DUCK_BACK: usize = 15;
}

const G_TUNE: &str = "Pitch and voices";
const G_TIME: &str = "Timing";
const G_ARP: &str = "Arpeggiator";
const G_WIDE: &str = "Stereo";
const G_SEND: &str = "Sends";
const G_DUCK: &str = "Sidechain";

pub const ARP_TICKS: [f64; 6] = [96.0, 48.0, 32.0, 24.0, 16.0, 12.0];

/// Настройки, которые есть у каждого канала и не зависят от инструмента.
pub static CHANNEL: [PDef; 16] = [
    d(G_TUNE, "Transpose", -24.0, 24.0, 0.0, Semi, "Moves the notes up or down in semitones"),
    d(G_TUNE, "Cents", -100.0, 100.0, 0.0, Int, "Fine tuning, 100 cents make one semitone"),
    d(G_TUNE, "Voice limit", 0.0, 12.0, 0.0, Int, "How many notes may sound at once. 1 makes the channel monophonic, 0 removes the limit"),
    d(G_TIME, "Gate", 0.1, 2.0, 1.0, Pct, "Shortens or stretches every note"),
    d(G_TIME, "Late", 0.0, 1.0, 0.0, Pct, "Plays the channel later by a part of a step"),
    d(G_TIME, "Swing", 0.0, 1.0, 1.0, Pct, "How much of the project swing this channel follows"),
    d(G_ARP, "Mode", 0.0, 4.0, 0.0, Choice(&["Off", "Up", "Down", "Up and down", "Random"]), "Plays the notes of a held chord one after another"),
    d(G_ARP, "Arp rate", 0.0, 5.0, 3.0, Choice(&["1/4", "1/8", "1/8 triplet", "1/16", "1/16 triplet", "1/32"]), "How often the arpeggiator plays"),
    d(G_ARP, "Octaves", 1.0, 4.0, 1.0, Int, "How many octaves the arpeggiator climbs"),
    d(G_ARP, "Arp gate", 0.1, 1.0, 0.7, Pct, "Length of every arpeggiator note"),
    d(G_WIDE, "Width", 0.0, 2.0, 1.0, Num, "0 is mono, 1 is unchanged, 2 is very wide"),
    d(G_WIDE, "Polarity", 0.0, 1.0, 0.0, Choice(&["Normal", "Inverted"]), "Flips the wave. Helps when two layered kicks cancel each other"),
    d(G_SEND, "Send A", 0.0, 1.0, 0.0, Pct, "How much of the channel goes to bus A"),
    d(G_SEND, "Send B", 0.0, 1.0, 0.0, Pct, "How much of the channel goes to bus B"),
    d(G_DUCK, "Duck", 0.0, 1.0, 0.7, Pct, "How far the channel dips on every hit of the source"),
    d(G_DUCK, "Recovery", 0.03, 1.0, 0.22, Sec, "How fast the channel comes back after the hit"),
];

impl FxKind {
    pub const ALL: [FxKind; 12] = [
        FxKind::Eq,
        FxKind::Comp,
        FxKind::Reverb,
        FxKind::Echo,
        FxKind::Drive,
        FxKind::Filter,
        FxKind::Chorus,
        FxKind::Phaser,
        FxKind::Lofi,
        FxKind::Pump,
        FxKind::Width,
        FxKind::Tune,
    ];
    pub fn defs(self) -> &'static [PDef] {
        match self {
            FxKind::Eq => &EQ_D,
            FxKind::Comp => &COMP_D,
            FxKind::Drive => &DRIVE_D,
            FxKind::Filter => &FILTER_D,
            FxKind::Chorus => &CHORUS_D,
            FxKind::Phaser => &PHASER_D,
            FxKind::Echo => &ECHO_D,
            FxKind::Reverb => &REVERB_D,
            FxKind::Lofi => &LOFI_D,
            FxKind::Pump => &PUMP_D,
            FxKind::Width => &WIDTH_D,
            FxKind::Tune => &TUNE_D,
            FxKind::Plugin => &[],
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            FxKind::Eq => "Equalizer",
            FxKind::Comp => "Compressor",
            FxKind::Drive => "Distortion",
            FxKind::Filter => "Filter",
            FxKind::Chorus => "Chorus",
            FxKind::Phaser => "Phaser",
            FxKind::Echo => "Delay",
            FxKind::Reverb => "Reverb",
            FxKind::Lofi => "Lo-fi",
            FxKind::Pump => "Pump",
            FxKind::Width => "Stereo width",
            FxKind::Tune => "Pitch correction",
            FxKind::Plugin => "Plugin",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            FxKind::Eq => "More or less bass, middle and highs",
            FxKind::Comp => "Evens out the level, makes the sound denser",
            FxKind::Drive => "Grit and warmth",
            FxKind::Filter => "Darkens or thins the sound",
            FxKind::Chorus => "Makes the sound wider and softer",
            FxKind::Phaser => "A slow swirling movement",
            FxKind::Echo => "Repeats in time with the track",
            FxKind::Reverb => "Space, from a room to a cathedral",
            FxKind::Lofi => "Cassette, vinyl and early digital sound",
            FxKind::Pump => "The level dips in time with the kick",
            FxKind::Width => "Wider or narrower in headphones",
            FxKind::Tune => "Pulls a voice to the notes of the key",
            FxKind::Plugin => "VST3 effect installed on this computer",
        }
    }
}