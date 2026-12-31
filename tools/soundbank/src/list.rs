//! Из каких записей собран каждый инструмент.
use crate::prep::Shape::{self, *};

/// Откуда берутся записи.
pub enum From {
    /// Папка и шаблон имени: `{n}` нота, `{k}` номер клавиши, `{i}` номер по порядку,
    /// `{v}` сила, `{v1}` сила одной буквой, `{r}` повтор, `{r1}` повтор одной буквой, `{*}` что угодно.
    Files(&'static str, &'static str),
    Sfz(&'static str),
    /// Номер инструмента в MuseScore_General.
    Sf3(usize),
    /// Удары из барабанной установки MuseScore_General: номера клавиш.
    Kit(&'static [i32]),
    /// Эффект, посчитанный в `made.rs`.
    Made(&'static str),
}

pub struct Part {
    pub from: From,
    pub shape: Shape,
    pub short: bool,
    /// Какие ноты брать из этой части.
    pub keys: (f32, f32),
    /// Брать каждую N-ю ноту.
    pub every: usize,
    /// Самое большее повторов.
    pub rr: usize,
    /// Разложить записи по громкости на столько слоёв (для барабанов без явных слоёв).
    pub bins: usize,
    pub pop: Option<bool>,
    /// Имена не говорят о высоте: ноту каждой записи определяем на слух.
    pub free: bool,
    /// Известный сдвиг октавы, когда на слух её не определить.
    pub shift: Option<f32>,
    /// Шум без высоты: запись звучит как есть на ноте C4 и тянется на всю клавиатуру.
    pub raw: bool,
    /// Ровнять не по громкости, а по пику.
    pub peak: Option<f32>,
    /// Взять столько секунд от начала и развернуть задом наперёд.
    pub back: Option<f32>,
}

const fn part(from: From, shape: Shape) -> Part {
    Part { from, shape, short: false, keys: (0.0, 127.0), every: 1, rr: 4, bins: 0, pop: None, free: false, shift: None, raw: false, peak: None, back: None }
}
const fn files(dir: &'static str, name: &'static str, shape: Shape) -> Part {
    part(From::Files(dir, name), shape)
}

impl Part {
    const fn stac(mut self) -> Self {
        self.short = true;
        self.rr = 2;
        self
    }
    const fn range(mut self, lo: f32, hi: f32) -> Self {
        self.keys = (lo, hi);
        self
    }
    const fn every(mut self, n: usize) -> Self {
        self.every = n;
        self
    }
    const fn rr(mut self, n: usize) -> Self {
        self.rr = n;
        self
    }
    const fn bins(mut self, n: usize) -> Self {
        self.bins = n;
        self
    }
    const fn free(mut self) -> Self {
        self.free = true;
        self
    }
    const fn shift(mut self, by: f32) -> Self {
        self.shift = Some(by);
        self
    }
    const fn raw(mut self, peak: f32) -> Self {
        self.raw = true;
        self.peak = Some(peak);
        self
    }
    const fn back(mut self, secs: f32) -> Self {
        self.back = Some(secs);
        self.peak = Some(0.5);
        self
    }
    const fn pop(mut self, kick: bool) -> Self {
        self.pop = Some(kick);
        self
    }
}

const TR: &str = "vsco/Brass/Trumpet";
const HN: &str = "vsco/Brass/F Horn";
const TB: &str = "vsco/Brass/Tenor Trombone";
const TU: &str = "vsco/Brass/Tuba";
const VN: &str = "vsco/Strings/Violin Section";
const VA: &str = "vsco/Strings/Viola Section";
const VC: &str = "vsco/Strings/Cello Section";
const KIT: &str = "virt/Samples/mid";
const HIT: &str = "vcsl/Idiophones/Struck Idiophones";
const SKIN: &str = "vcsl/Membranophones/Struck Membranophones";
const SAX: &str = "sax";

pub static LIST: &[(&str, &[Part])] = &[
    // Пианино
    ("grand", &[files("sal/Samples", "{n}v{v}.flac", Ring(9.5))]),
    ("upright", &[files("vcsl/Chordophones/Zithers/Upright Piano, Knight", "Player_vl{v}_rr1_{n}.wav", Ring(9.0))]),
    ("cp80", &[files("greg/CP80", "{k}-{n}-{v}.flac", Ring(8.0))]),
    ("harpsichord", &[files("vcsl/Chordophones/Zithers/Harpsichord, French", "Harpsi2_Normal_{n}_rr1_Main.wav", Ring(7.0))]),
    // Клавишные
    ("rhodes", &[part(From::Sfz("gm/Discord GM/Melodic/005-Electric Piano 1.sfz"), Ring(8.0))]),
    ("wurli", &[files("greg/Wurlitzer EP200", "{n}{v}.flac", Ring(6.0))]),
    ("pianet", &[files("greg/Pianet T", "{k}_{n}_{v}.flac", Ring(6.0))]),
    ("fmpiano", &[files("vcsl/Electrophones/TX81Z/FM Piano", "FMPiano_{n}_vl{v}.wav", Ring(6.0))]),
    ("clav", &[files("vcsl/Electrophones/TX81Z/Clavisynth", "Clavisynth_{n}_vl{v}.wav", Ring(5.0)).shift(12.0)]),
    ("celesta", &[part(From::Sf3(8), Ring(5.0))]),
    ("musicbox", &[part(From::Sf3(10), Ring(5.0))]),
    // Органы и меха
    (
        "pipe",
        &[
            files("vcsl/Aerophones/Edge-blown Aerophones/Pipe Organ", "Rode_Man3Open_{n}.wav", Hold).range(36.0, 127.0),
            files("vcsl/Aerophones/Edge-blown Aerophones/Pipe Organ", "Rode_Pedal_{n}.wav", Hold).range(0.0, 35.5),
        ],
    ),
    ("drawbar", &[part(From::Sfz("x_drawbar"), Hold)]),
    ("rockorgan", &[part(From::Sfz("x_rockorgan"), Hold)]),
    ("accordion", &[part(From::Sfz("x_accordion"), Hold)]),
    ("harmonica", &[files("vcsl/Aerophones/Free Aerophones", "Hohner-Special20_Normal_{n}.wav", Hold)]),
    // Гитары
    ("nylon", &[part(From::Sfz("x_nylon"), Ring(6.0)).every(2)]),
    ("steel", &[part(From::Sfz("gm/Discord GM/Melodic/026-Acoustic Guitar (steel).sfz"), Ring(7.0))]),
    ("clean", &[part(From::Sfz("x_clean"), Ring(7.0))]),
    ("twang", &[files("bg", "twang_{n}_{v}_rr{r}.wav", Ring(6.0)).rr(2)]),
    ("jazzguitar", &[files("emily/notes", "{n}_{v}_rr{r}.wav", Ring(6.0)).rr(1)]),
    ("dist", &[part(From::Sfz("x_dist2"), Ring(6.0)).rr(2)]),
    ("banjo", &[part(From::Sf3(105), Ring(4.0))]),
    ("sitar", &[part(From::Sfz("gm/Discord GM/Melodic/105-Sitar.sfz"), Ring(6.0))]),
    ("koto", &[part(From::Sf3(107), Ring(4.0))]),
    // Басы
    ("fingerbass", &[part(From::Sfz("gm/Discord GM/Melodic/034-Electric Bass (finger).sfz"), Ring(6.0))]),
    ("growlbass", &[files("growl/sustain", "{n}_{v}_rr{r}.wav", Ring(6.0)).rr(1)]),
    ("uprightbass", &[files("dbl/pizz", "pizz_{n}_{v1}{r1}.wav", Ring(5.0)).rr(2)]),
    ("slapbass", &[part(From::Sf3(36), Ring(4.0))]),
    ("fretless", &[part(From::Sf3(35), Ring(5.0))]),
    // Медные
    (
        "trumpet",
        &[
            files(TR, "Sum_SHTrumpet_susvib_{n}_v{v}_rr{r}.wav", Hold),
            files(TR, "Sum_SHTrumpet_stac_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac(),
        ],
    ),
    ("mutedtrumpet", &[files(TR, "Sum_SHTrumpet_harmonM-sus_{n}_v{v}_rr{r}.wav", Hold)]),
    ("horn", &[files(HN, "MOHorn_sus_{n}_v{v}_{r}.wav", Hold), files(HN, "MOHorn_stac_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac()]),
    ("trombone", &[files(TB, "tenortbn_sus_{n}_v{v}_{r}.wav", Hold), files(TB, "tenortbn_stac_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac()]),
    ("tuba", &[files(TU, "Tuba3_sus_{n}_v{v}_rr{r}_Mid.wav", Hold), files(TU, "Tuba3_stac_{n}_v{v}_rr{r}_Sum.wav", Hit(1.2)).stac()]),
    (
        "brass",
        &[
            files(TU, "Tuba3_sus_{n}_v{v}_rr{r}_Mid.wav", Hold).range(0.0, 39.5),
            files(TB, "tenortbn_sus_{n}_v{v}_{r}.wav", Hold).range(39.5, 57.5),
            files(TR, "Sum_SHTrumpet_susvib_{n}_v{v}_rr{r}.wav", Hold).range(57.5, 127.0),
            files(TU, "Tuba3_stac_{n}_v{v}_rr{r}_Sum.wav", Hit(1.2)).stac().range(0.0, 39.5),
            files(TB, "tenortbn_stac_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac().range(39.5, 57.5),
            files(TR, "Sum_SHTrumpet_stac_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac().range(57.5, 127.0),
        ],
    ),
    // Саксофоны
    ("altosax", &[files(SAX, "alt_{v}_{i}.flac", Hold).every(2)]),
    ("tenorsax", &[files(SAX, "ten_{v}_{i}.flac", Hold).every(2)]),
    ("barisax", &[files(SAX, "bar_{v}_{i}.flac", Hold).every(2)]),
    // Деревянные
    ("flute", &[files("vsco/Woodwinds/Flute", "LDFlute_susvib_{n}_v{v}_{r}.wav", Hold), files("vsco/Woodwinds/Flute", "LDFlute_stac_{n}_v{v}_rr{r}.wav", Hit(1.0)).stac()]),
    (
        "clarinet",
        &[files("vsco/Woodwinds/Clarinet", "DCClar_susLong_{n}_v{v}_rr{r}_sum.wav", Hold), files("vsco/Woodwinds/Clarinet", "DCClar_stac_{n}_v{v}_rr{r}_sum.wav", Hit(1.0)).stac()],
    ),
    ("oboe", &[files("vsco/Woodwinds/Oboe", "Oboe_Vib_{n}_v{v}_Main.wav", Hold), files("vsco/Woodwinds/Oboe", "Oboe_Stacc_{n}_v{v}_rr{r}_Main.wav", Hit(1.0)).stac()]),
    ("bassoon", &[files("vsco/Woodwinds/Bassoon/vib", "PSBassoon_{n}_v{v}_{r}.wav", Hold), files("vsco/Woodwinds/Bassoon/stac", "PSBassoon_{n}_v{v}_rr{r}.wav", Hit(1.0)).stac()]),
    ("piccolo", &[files("vsco/Woodwinds/Piccolo", "piccolo_{n}_sustain{r}.wav", Hold)]),
    ("recorder", &[files("vcsl/Aerophones/Edge-blown Aerophones/Baroque Alto Recorder", "AltRecorder_SusVib_{n}_rr{r}_Main.wav", Hold)]),
    ("panflute", &[part(From::Sf3(75), Hold)]),
    // Струнные
    (
        "strings",
        &[
            files(VC, "susvib_{n}_v{v}_{r}.wav", Hold).range(0.0, 51.5),
            files(VA, "ViolaEns_susvib_{n}_v{v}_{r}.wav", Hold).range(51.5, 61.5),
            files(VN, "VlnEns_susVib_{n}_v{v}.wav", Hold).range(61.5, 127.0),
            files(VC, "spic_{n}_v{v}_RR{r}.wav", Hit(1.2)).stac().range(0.0, 55.5),
            files(VN, "VlnEns_Spic_{n}_v{v}_rr{r}.wav", Hit(1.2)).stac().range(55.5, 127.0),
        ],
    ),
    ("cellos", &[files(VC, "susvib_{n}_v{v}_{r}.wav", Hold), files(VC, "spic_{n}_v{v}_RR{r}.wav", Hit(1.2)).stac()]),
    ("tremolo", &[files(VC, "trem_{n}_v{v}_{r}.wav", Hold).range(0.0, 55.5), files(VN, "VlnEns_Trem_{n}_v{v}.wav", Hold).range(55.5, 127.0)]),
    ("pizzicato", &[files(VC, "pizzT_{n}_v{v}_RR{r}.wav", Hit(2.0)).range(0.0, 55.5), files(VN, "VlnEns_Pizz_{n}_v{v}_rr{r}.wav", Hit(2.0)).range(55.5, 127.0)]),
    ("violin", &[files("vsco/Strings/Solo Violin", "LLVln_ArcoVib_{n}_{v}.wav", Hold), files("vsco/Strings/Solo Violin", "LLVln_spic_{n}_v{v}_rr{r}.wav", Hit(1.0)).stac()]),
    ("harp", &[files("vcsl/Chordophones/Composite Chordophones/Concert Harp", "KSHarp_{n}_{v}{r1}.wav", Ring(6.0)).rr(1)]),
    // Голоса
    ("choir", &[part(From::Sf3(52), Hold)]),
    ("oohs", &[part(From::Sf3(53), Hold)]),
    // Колокольчики и палочки
    (
        "vibraphone",
        &[files("vcsl/Idiophones/Struck Idiophones/Vibraphone", "Vibes_soft_{n}_v{v}_rr1_Main.wav", Ring(7.0)), files("vcsl/Idiophones/Struck Idiophones/Vibraphone", "Vibes_hard_{n}_v{v}_rr1_Main.wav", Ring(7.0))],
    ),
    ("marimba", &[files("vcsl/Idiophones/Struck Idiophones/Marimba", "Marimba_hit_Outrigger_{n}_{v}_{r}.wav", Ring(3.0))]),
    ("xylophone", &[files("vcsl/Idiophones/Struck Idiophones/Xylophone", "Xylo_Medium_{n}_{v}_{r}_far.wav", Ring(2.5))]),
    ("glockenspiel", &[files("vcsl/Idiophones/Struck Idiophones/Glockenspiel", "glock_{v}_{n}_{r}.wav", Ring(5.0)).shift(12.0)]),
    ("tubular", &[files("vcsl/Idiophones/Struck Idiophones/Tubular Bells 1", "chimes_{n}_{v}_rr{r}.wav", Ring(8.0))]),
    ("kalimba", &[files("vcsl/Idiophones/Plucked Idiophones/Kalimba, Kenya", "Mbira6_Normal_MainSpirit_{n}_k{*}_vl{*}_rr{*}.wav", Ring(4.0)).rr(1)]),
    ("steeldrums", &[part(From::Sf3(114), Ring(4.0))]),
    ("timpani", &[files("vsco/Percussion/Timpani", "Timpani{i}_Hit_v{v}_rr{r}_Sum.wav", Ring(4.0)).rr(2).free()]),
    // Сэмплы: готовые звуки и эффекты
    ("chop", &[part(From::Sf3(52), Hit(0.55)).range(40.0, 80.0)]),
    ("orchhit", &[part(From::Sf3(55), Hit(1.2))]),
    ("revpiano", &[files("sal/Samples", "{n}v11.flac", Hit(2.6)).range(34.0, 98.0).every(2).rr(1).back(2.4)]),
    ("fx.taiko", &[part(From::Sf3(116), Hit(1.1)).raw(0.5)]),
    ("fx.scratch", &[part(From::Kit(&[29, 30]), Hit(0.3)).raw(0.45)]),
    ("fx.revcym", &[files(KIT, "mid_crash_crash_vl3_rr1.flac", Hit(3.0)).raw(0.45).back(2.8)]),
    ("fx.riser", &[part(From::Made("riser"), Hit(4.0)).raw(0.42)]),
    ("fx.impact", &[part(From::Made("impact"), Hit(4.2)).raw(0.52)]),
    ("fx.tape", &[part(From::Made("tape"), Hit(2.0)).raw(0.42)]),
    ("fx.zap", &[part(From::Made("zap"), Hit(0.6)).raw(0.42)]),
    ("fx.siren", &[part(From::Made("siren"), Hold).raw(0.3)]),
    ("fx.vinyl", &[part(From::Made("vinyl"), Hold).raw(0.42)]),
    ("fx.sea", &[part(From::Made("sea"), Hold).raw(0.42)]),
    ("fx.birds", &[part(From::Sf3(123), Hit(1.5)).raw(0.35)]),
    ("fx.phone", &[part(From::Sf3(124), Hit(2.9)).raw(0.35)]),
    ("fx.applause", &[part(From::Sf3(126), Hold).raw(0.45).rr(1)]),
    // Барабаны: студийная установка
    ("studio.0", &[files(KIT, "mid_kick_snon_vl{v}_rr{r}.flac", Hit(1.2))]),
    ("studio.1", &[files(KIT, "mid_snare_center_vl{r}.flac", Hit(1.2)).bins(5)]),
    ("studio.3", &[files(KIT, "mid_hh_closed_vl{v}_rr{r}.flac", Hit(0.8))]),
    ("studio.4", &[files(KIT, "mid_hh_open_vl{v}_rr{r}.flac", Hit(2.2))]),
    ("studio.5", &[files(KIT, "mid_htom_center_vl{r}.flac", Hit(1.6)).bins(4)]),
    ("studio.7", &[files(KIT, "mid_snare_crossstick_vl{r}.flac", Hit(0.7)).bins(4)]),
    ("studio.10", &[files(KIT, "mid_crash_crash_vl{v}_rr{r}.flac", Hit(5.0)).rr(2)]),
    ("studio.11", &[files(KIT, "mid_ride_ride_vl{v}_rr{r}.flac", Hit(3.5)).rr(3)]),
    ("studio.18", &[files(KIT, "mid_ltom_center_vl{r}.flac", Hit(1.8)).bins(4)]),
    // Плотная установка для поп-музыки и рока
    ("pop.0", &[files(KIT, "mid_kick_snon_vl{v}_rr{r}.flac", Hit(0.7)).pop(true)]),
    ("pop.1", &[files(SKIN, "Snare2_HitSN_v{v}_rr{r}_Mid.wav", Hit(0.9)).pop(false)]),
    ("pop.5", &[files(KIT, "mid_htom_center_vl{r}.flac", Hit(1.0)).bins(3).pop(false)]),
    ("pop.18", &[files(KIT, "mid_ltom_center_vl{r}.flac", Hit(1.0)).bins(3).pop(false)]),
    // Перкуссия, общая для обеих установок
    ("perc.2", &[files(HIT, "Clap_rr{r}.wav", Hit(0.8)).rr(6)]),
    ("perc.6", &[files(SKIN, "Conga_HitN_v{v}_rr{r}_Sum.wav", Hit(1.0))]),
    ("perc.8", &[files(HIT, "Mid_ShakerHighFaster_Down_rr{r}.wav", Hit(0.4)), files(HIT, "Mid_ShakerHighFaster_Up_rr{r}.wav", Hit(0.4))]),
    ("perc.9", &[files(HIT, "Cowbell1_Hit_v{v}_rr{r}_Mid.wav", Hit(0.9))]),
    ("perc.12", &[files(HIT, "Tamb1_Hit_v{v}_rr{r}_Mid.wav", Hit(0.9))]),
    ("perc.13", &[files(SKIN, "BongoH_Hit1_v{v}_rr{r}_Mid.wav", Hit(0.8))]),
    ("perc.14", &[files(HIT, "Claves1_Hit_v{v}_rr{r}_Mid.wav", Hit(0.5))]),
    ("perc.15", &[files(HIT, "Triangle1_Hit_v{v}_rr{r}_Mid.wav", Hit(3.0))]),
    ("perc.16", &[files(HIT, "wood_click_{v}_rr{r}.wav", Hit(0.5))]),
    ("perc.17", &[files(HIT, "Guiro_Med_rr{r}_Mid.wav", Hit(0.8))]),
    ("perc.19", &[files(HIT, "Cajon_hit1_{v}_rr{r}.wav", Hit(0.8))]),
];
