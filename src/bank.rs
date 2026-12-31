//! Оглавление звукового банка. Этот файл общий для программы и для `tools/soundbank`.
use serde::{Deserialize, Serialize};

/// Метка в конце файла, к которому приклеен банк: по ней программа его находит.
pub const MAGIC: &[u8; 8] = b"TAKTBANK";

/// Одна запись: где лежит и как её прочитать.
#[derive(Serialize, Deserialize, Clone)]
pub struct Clip {
    pub at: u64,
    pub len: u32,
    pub frames: u32,
    pub ch: u8,
    pub sr: u32,
}

/// Где на клавиатуре и при какой силе звучит запись.
#[derive(Serialize, Deserialize, Clone)]
pub struct Zone {
    pub clip: u32,
    /// Нота записи, дробная часть исправляет строй.
    pub root: f32,
    pub lo: u8,
    pub hi: u8,
    pub vlo: u8,
    pub vhi: u8,
    /// Номер варианта среди одинаковых: повторы не звучат копиями.
    pub rr: u8,
    /// Отрывистый штрих для коротких нот.
    pub short: bool,
    pub gain: f32,
    /// Петля в сэмплах, `b == 0` значит без петли.
    pub a: u32,
    pub b: u32,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Entry {
    pub id: String,
    pub zones: Vec<Zone>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct Index {
    pub clips: Vec<Clip>,
    pub sets: Vec<Entry>,
}
