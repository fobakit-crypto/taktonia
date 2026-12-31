//! Каталог звуков по семействам: пианино, гитары, духовые и так далее. Из него собран список на экране.
use crate::model::Instrument;
use crate::params::{DRUMS, InstKind};
use crate::styles;

/// Живой инструмент из каталога.
pub struct Sound {
    pub name: &'static str,
    /// Имя набора записей в банке.
    pub id: &'static str,
    /// Что именно записано. Имена собственные, не переводятся.
    pub made: &'static str,
    /// Нота, на которой инструмент звучит лучше всего.
    pub home: u8,
    /// Отличия от обычных настроек: номер ручки и значение.
    pub set: &'static [(usize, f32)],
}

pub struct Family {
    pub name: &'static str,
    pub about: &'static str,
    pub icon: Pic,
    pub sounds: &'static [Sound],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pic {
    Piano,
    Keys,
    Organ,
    Guitar,
    Bass,
    Brass,
    Sax,
    Wind,
    Strings,
    Voice,
    Bells,
    Drum,
    Synth,
    Pads,
    File,
    Plug,
}

const fn s(name: &'static str, id: &'static str, made: &'static str, home: u8, set: &'static [(usize, f32)]) -> Sound {
    Sound { name, id, made, home, set }
}

pub static FAMILIES: [Family; 12] = [
    Family {
        name: "Pianos",
        about: "Grand, upright, felt and other pianos",
        icon: Pic::Piano,
        sounds: &[
            s("Concert grand", "grand", "Yamaha C5", 60, &[(5, 0.35)]),
            s("Upright piano", "upright", "Knight", 60, &[(5, 0.35)]),
            s("Felt piano", "upright", "Knight", 60, &[(0, 0.24), (1, 0.35), (5, 0.6)]),
            s("Honky-tonk", "upright", "Knight", 60, &[(0, 0.62), (2, 0.65), (5, 0.35)]),
            s("Electric grand", "cp80", "Yamaha CP-80", 60, &[(5, 0.35)]),
            s("Harpsichord", "harpsichord", "", 60, &[(1, 0.2), (5, 0.25)]),
        ],
    },
    Family {
        name: "Electric keys",
        about: "Rhodes, Wurlitzer, clav, celesta, music box",
        icon: Pic::Keys,
        sounds: &[
            s("Rhodes", "rhodes", "Fender Rhodes", 60, &[(5, 0.3)]),
            s("Wurlitzer", "wurli", "Wurlitzer EP200", 60, &[(5, 0.25)]),
            s("Pianet", "pianet", "Hohner Pianet T", 60, &[(5, 0.2)]),
            s("Eighties keys", "fmpiano", "Yamaha TX81Z", 60, &[(5, 0.4)]),
            s("Clavinet", "clav", "Yamaha TX81Z", 48, &[(5, 0.08)]),
            s("Celesta", "celesta", "", 72, &[(5, 0.8)]),
            s("Music box", "musicbox", "", 72, &[(5, 1.2)]),
        ],
    },
    Family {
        name: "Organs",
        about: "Church, jazz and rock organs, accordion, harmonica",
        icon: Pic::Organ,
        sounds: &[
            s("Church organ", "pipe", "", 60, &[(1, 0.1), (5, 0.5)]),
            s("Jazz organ", "drawbar", "Drawbar organ", 60, &[(1, 0.2), (5, 0.08)]),
            s("Rock organ", "rockorgan", "Drawbar organ", 60, &[(1, 0.2), (5, 0.08)]),
            s("Accordion", "accordion", "Hohner", 60, &[(5, 0.12)]),
            s("Harmonica", "harmonica", "Hohner Special 20", 72, &[(5, 0.12)]),
        ],
    },
    Family {
        name: "Guitars",
        about: "Acoustic, electric and distorted, banjo, sitar, koto",
        icon: Pic::Guitar,
        sounds: &[
            s("Nylon guitar", "nylon", "", 55, &[(5, 0.25)]),
            s("Steel guitar", "steel", "Martin HD-28", 55, &[(5, 0.25)]),
            s("Clean electric", "clean", "Fender", 55, &[(5, 0.2)]),
            s("Twang guitar", "twang", "Gretsch Anniversary", 55, &[(5, 0.2)]),
            s("Jazz guitar", "jazzguitar", "Epiphone", 55, &[(5, 0.25)]),
            s("Distorted guitar", "dist", "Fender", 45, &[(1, 0.2), (5, 0.12)]),
            s("Banjo", "banjo", "", 60, &[(5, 0.3)]),
            s("Sitar", "sitar", "", 55, &[(5, 0.5)]),
            s("Koto", "koto", "", 60, &[(5, 0.5)]),
        ],
    },
    Family {
        name: "Basses",
        about: "Bass guitars and a double bass",
        icon: Pic::Bass,
        sounds: &[
            s("Finger bass", "fingerbass", "", 36, &[(5, 0.12)]),
            s("Growl bass", "growlbass", "Squier Jazz Bass", 36, &[(5, 0.12)]),
            s("Upright bass", "uprightbass", "Otto Rubner, 1958", 36, &[(5, 0.2)]),
            s("Slap bass", "slapbass", "", 36, &[(5, 0.1)]),
            s("Fretless bass", "fretless", "", 36, &[(5, 0.15)]),
        ],
    },
    Family {
        name: "Brass",
        about: "Trumpet, horn, trombone, tuba and the whole section",
        icon: Pic::Brass,
        sounds: &[
            s("Trumpet", "trumpet", "", 67, &[(5, 0.18)]),
            s("Muted trumpet", "mutedtrumpet", "", 67, &[(5, 0.18)]),
            s("French horn", "horn", "", 53, &[(5, 0.25)]),
            s("Trombone", "trombone", "", 53, &[(5, 0.2)]),
            s("Tuba", "tuba", "", 36, &[(5, 0.2)]),
            s("Brass section", "brass", "", 60, &[(2, 0.5), (5, 0.22), (6, 1.3)]),
        ],
    },
    Family {
        name: "Saxophones",
        about: "Alto, tenor and baritone",
        icon: Pic::Sax,
        sounds: &[
            s("Alto sax", "altosax", "", 65, &[(5, 0.15)]),
            s("Tenor sax", "tenorsax", "", 58, &[(5, 0.15)]),
            s("Baritone sax", "barisax", "", 48, &[(5, 0.15)]),
        ],
    },
    Family {
        name: "Woodwinds",
        about: "Flute, clarinet, oboe, bassoon and more",
        icon: Pic::Wind,
        sounds: &[
            s("Flute", "flute", "", 72, &[(5, 0.2)]),
            s("Clarinet", "clarinet", "", 60, &[(5, 0.18)]),
            s("Oboe", "oboe", "", 67, &[(5, 0.18)]),
            s("Bassoon", "bassoon", "", 48, &[(5, 0.18)]),
            s("Piccolo", "piccolo", "", 84, &[(5, 0.18)]),
            s("Recorder", "recorder", "", 72, &[(5, 0.15)]),
            s("Pan flute", "panflute", "", 72, &[(5, 0.25)]),
        ],
    },
    Family {
        name: "Strings",
        about: "Violins, cellos, the whole section, harp",
        icon: Pic::Strings,
        sounds: &[
            s("String section", "strings", "", 60, &[(5, 0.45)]),
            s("Violin", "violin", "", 67, &[(5, 0.25)]),
            s("Cellos", "cellos", "", 48, &[(5, 0.4)]),
            s("Tremolo strings", "tremolo", "", 60, &[(5, 0.45)]),
            s("Pizzicato", "pizzicato", "", 60, &[(5, 0.6)]),
            s("Harp", "harp", "", 60, &[(5, 1.6)]),
        ],
    },
    Family {
        name: "Voices",
        about: "Choir singing ah and ooh",
        icon: Pic::Voice,
        sounds: &[s("Choir ah", "choir", "", 60, &[(5, 0.6)]), s("Choir ooh", "oohs", "", 60, &[(5, 0.6)])],
    },
    Family {
        name: "Bells and mallets",
        about: "Vibraphone, marimba, bells, kalimba, timpani",
        icon: Pic::Bells,
        sounds: &[
            s("Vibraphone", "vibraphone", "", 65, &[(5, 1.2)]),
            s("Marimba", "marimba", "", 60, &[(5, 0.8)]),
            s("Xylophone", "xylophone", "", 72, &[(5, 0.8)]),
            s("Glockenspiel", "glockenspiel", "", 84, &[(5, 1.5)]),
            s("Tubular bells", "tubular", "", 67, &[(5, 2.5)]),
            s("Kalimba", "kalimba", "Mbira", 65, &[(5, 1.0)]),
            s("Steel drums", "steeldrums", "", 67, &[(5, 0.6)]),
            s("Timpani", "timpani", "", 45, &[(5, 1.5)]),
        ],
    },
    Family {
        name: SAMPLES,
        about: "Vocal chops, orchestra hits, risers, impacts, vinyl and other effects",
        icon: Pic::Pads,
        sounds: &[
            s("Vocal chop", "chop", "", 64, &[]),
            s("Orchestra hit", "orchhit", "", 60, &[]),
            s("Reverse piano", "revpiano", "", 60, &[]),
            s("Reverse cymbal", "fx.revcym", "", 60, &[]),
            s("Noise riser", "fx.riser", "", 60, &[]),
            s("Impact", "fx.impact", "", 60, &[]),
            s("Taiko", "fx.taiko", "", 60, &[]),
            s("Scratch", "fx.scratch", "", 60, &[]),
            s("Tape stop", "fx.tape", "", 60, &[]),
            s("Siren", "fx.siren", "", 60, &[(4, 0.02), (5, 0.1)]),
            s("Zap", "fx.zap", "", 60, &[]),
            s("Vinyl crackle", "fx.vinyl", "", 60, &[(4, 0.05), (5, 0.3)]),
            s("Sea", "fx.sea", "", 60, &[(4, 0.4), (5, 1.2)]),
            s("Birds", "fx.birds", "", 60, &[]),
            s("Telephone", "fx.phone", "", 60, &[]),
            s("Applause", "fx.applause", "", 60, &[(4, 0.1), (5, 0.8)]),
        ],
    },
];

/// Семейство готовых сэмплов и эффектов.
pub const SAMPLES: &str = "Samples";

pub fn is_sample(id: &str) -> bool {
    FAMILIES.iter().any(|f| f.name == SAMPLES && f.sounds.iter().any(|s| s.id == id))
}

/// Виды синтеза в порядке показа.
pub const SYNTHS: [InstKind; 8] = [InstKind::Wave, InstKind::Sub, InstKind::Bell, InstKind::Fm, InstKind::Pluck, InstKind::Organ, InstKind::Choir, InstKind::Piano];

/// Разделы списка звуков: сначала семейства, потом ударные, синтезаторы и свой звук.
pub const DRUM_PAGE: usize = FAMILIES.len();
pub const SYNTH_PAGE: usize = DRUM_PAGE + 1;
pub const OWN_PAGE: usize = DRUM_PAGE + 2;
pub const PLUG_PAGE: usize = DRUM_PAGE + 3;
pub const PAGES: usize = DRUM_PAGE + 4;

/// Название, пояснение и рисунок раздела.
pub fn page(k: usize) -> (&'static str, &'static str, Pic) {
    match k {
        DRUM_PAGE => ("Drums", InstKind::Drum.about(), Pic::Drum),
        SYNTH_PAGE => ("Synthesizers", "Leads, pads, 808 bass, FM and other electronic sounds", Pic::Synth),
        OWN_PAGE => ("Your own sound", InstKind::Sampler.about(), Pic::File),
        PLUG_PAGE => ("Plugins", InstKind::Plugin.about(), Pic::Plug),
        _ => (FAMILIES[k].name, FAMILIES[k].about, FAMILIES[k].icon),
    }
}

pub fn page_of(i: &Instrument) -> usize {
    match i.kind {
        InstKind::Real => FAMILIES.iter().position(|f| f.sounds.iter().any(|s| s.id == i.sample)).unwrap_or(0),
        InstKind::Drum => DRUM_PAGE,
        InstKind::Sampler => OWN_PAGE,
        InstKind::Plugin => PLUG_PAGE,
        _ => SYNTH_PAGE,
    }
}

pub fn pic(i: &Instrument) -> Pic {
    page(page_of(i)).2
}

/// Как называется звук: имя из каталога, барабан или готовый звук синтезатора.
pub fn title(i: &Instrument) -> &str {
    match i.kind {
        InstKind::Plugin => i.vst.as_ref().map_or(i.kind.title(), |v| &v.name),
        InstKind::Real => of(i).map_or("Live instrument", |x| x.1.name),
        InstKind::Drum => DRUMS[(i.p[0].round() as usize).min(DRUMS.len() - 1)],
        k => k.presets().iter().find(|x| styles::preset(k, x.0).p == i.p).map_or(k.title(), |x| x.0),
    }
}

/// Стандартные 128 инструментов MIDI нашими звуками. Электронные звучат синтезатором.
const MIDI: [&str; 128] = [
    "Concert grand", "Concert grand", "Electric grand", "Honky-tonk", "Rhodes", "Eighties keys", "Harpsichord", "Clavinet",
    "Celesta", "Glockenspiel", "Music box", "Vibraphone", "Marimba", "Xylophone", "Tubular bells", "Kalimba",
    "Jazz organ", "Jazz organ", "Rock organ", "Church organ", "Church organ", "Accordion", "Harmonica", "Accordion",
    "Nylon guitar", "Steel guitar", "Jazz guitar", "Clean electric", "Twang guitar", "Distorted guitar", "Distorted guitar", "Distorted guitar",
    "Upright bass", "Finger bass", "Growl bass", "Fretless bass", "Slap bass", "Slap bass", "Saw bass", "Saw bass",
    "Violin", "Violin", "Cellos", "Upright bass", "Tremolo strings", "Pizzicato", "Harp", "Timpani",
    "String section", "String section", "String ensemble", "String ensemble", "Choir ah", "Choir ooh", "Choir ah", "Orchestra hit",
    "Trumpet", "Trombone", "Tuba", "Muted trumpet", "French horn", "Brass section", "Brass", "Brass",
    "Alto sax", "Alto sax", "Tenor sax", "Baritone sax", "Oboe", "Oboe", "Bassoon", "Clarinet",
    "Piccolo", "Flute", "Recorder", "Pan flute", "Pan flute", "Pan flute", "Recorder", "Recorder",
    "Chiptune", "Bright lead", "Soft lead", "Bright lead", "Bright lead", "Soft lead", "Supersaw", "Saw bass",
    "Warm pad", "Warm pad", "Supersaw", "Choir ooh", "Frost pad", "Frost pad", "Warm pad", "Frost pad",
    "Frost pad", "Warm pad", "Glass pluck", "Frost pad", "Glass pluck", "Frost pad", "Glass pluck", "Frost pad",
    "Sitar", "Banjo", "Koto", "Koto", "Kalimba", "Accordion", "Violin", "Oboe",
    "Glockenspiel", "Phonk cowbell", "Steel drums", "Xylophone", "Taiko", "Timpani", "Timpani", "Reverse cymbal",
    "Clean electric", "Recorder", "Sea", "Birds", "Telephone", "Riser", "Applause", "Impact",
];

pub fn for_midi(n: u8) -> Instrument {
    let name = MIDI[n as usize & 127];
    let kind = SYNTHS.into_iter().find(|k| k.presets().iter().any(|p| p.0 == name)).unwrap_or(InstKind::Wave);
    by_name(name).map_or_else(|| styles::preset(kind, name), |s| s.make())
}

/// Номер инструмента для записи в MIDI-файл.
pub fn to_midi(i: &Instrument) -> Option<u8> {
    let name = title(i);
    MIDI.iter().position(|m| *m == name).map(|n| n as u8)
}

pub fn sounds() -> impl Iterator<Item = &'static Sound> {
    FAMILIES.iter().flat_map(|f| f.sounds)
}

pub fn by_id(id: &str) -> Option<&'static Sound> {
    sounds().find(|s| s.id == id)
}

pub fn by_name(name: &str) -> Option<&'static Sound> {
    sounds().find(|s| s.name == name)
}

impl Sound {
    pub fn make(&self) -> Instrument {
        let mut i = Instrument::new(InstKind::Real);
        i.sample = self.id.into();
        for (k, v) in self.set {
            i.p[*k] = *v;
        }
        i
    }
}

/// Какой строке каталога соответствует инструмент. Если ручки покрутили, берётся первый с теми же записями.
pub fn of(i: &Instrument) -> Option<(&'static Family, &'static Sound)> {
    if i.kind != InstKind::Real {
        return None;
    }
    let all = || FAMILIES.iter().flat_map(|f| f.sounds.iter().map(move |s| (f, s))).filter(|x| x.1.id == i.sample);
    all().find(|x| x.1.make().p == i.p).or_else(|| all().next())
}

/// Кому мы обязаны звуком. Показывается в программе: этого требуют лицензии.
pub struct Credit {
    pub what: &'static str,
    pub who: &'static str,
    pub licence: &'static str,
}

pub const CREDITS: [Credit; 13] = [
    Credit { what: "Salamander Grand Piano", who: "Alexander Holm", licence: "CC BY 3.0, creativecommons.org/licenses/by/3.0" },
    Credit { what: "Yamaha CP-80, Wurlitzer EP200, Hohner Pianet T", who: "Greg Sullivan, SFZ by kinwie", licence: "CC BY 3.0, creativecommons.org/licenses/by/3.0" },
    Credit { what: "MTG Solo Saxophones", who: "Music Technology Group, Universitat Pompeu Fabra, SFZ by kinwie", licence: "CC BY 4.0, creativecommons.org/licenses/by/4.0" },
    Credit { what: "MuseScore_General, based on FluidR3", who: "Frank Wen, Michael Cowgill, S. Christian Collins", licence: "MIT" },
    Credit { what: "VSCO 2 Community Edition, VCSL", who: "Versilian Studios", licence: "CC0" },
    Credit { what: "Virtuosity Drums", who: "Versilian Studios, Austin McMahon", licence: "CC0" },
    Credit { what: "Emily, Black and Green, Growlybass, Double bass", who: "Karoryfer Samples, D. Smolken", licence: "CC0" },
    Credit { what: "Rhodes, Martin steel guitar", who: "Jeff Learman", licence: "CC0" },
    Credit { what: "Killer Bass", who: "Karoryfer Samples", licence: "CC0" },
    Credit { what: "Sitar", who: "Dr. Narayan Bhagawan Raikar", licence: "CC0" },
    Credit { what: "Nylon guitar, FSBS electric guitars, organs", who: "FreePats project, Roberto, Strix SoundFont Team, setBfree", licence: "CC0" },
    Credit { what: "Button accordion", who: "Jeff Stauffer, michael02022, Piotr Barz, FreePats project", licence: "CC0" },
    Credit { what: "Discord GM Bank", who: "SFZ Discord community", licence: "CC0" },
];

/// Полный текст лицензии MuseScore_General. MIT требует прикладывать его целиком.
pub const MIT: &str = "Copyright (c) 2000-2002, 2008 Frank Wen <getfrank@gmail.com>
Mono version copyright (c) 2014-2017 Michael Cowgill
Copyright (c) 2018-2019 S. Christian Collins
Temple Blocks copyright (c) 2002 Ethan Winer
Drumline Cymbals copyright (c) 2016 Michael Schorsch

FluidR3 acknowledgements: Suren M. Seron, Scott Hanan, Steve Aupperle, Chris Gillman, Alex Taubr, Chris Prola, Andrew Klenk, Winfried Hubbe, Dylan, Tim, Gort, Uros Katic, Ethan Winer, Toby Smithe.

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.";
