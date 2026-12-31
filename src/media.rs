//! MP3, M4A и другие сжатые файлы. Кодеки берутся из самой Windows и загружаются на ходу:
//! в редакциях без них программа всё равно запускается, не работает только MP3.
use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::{E_POINTER, HMODULE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Result as Res, s, w};

use crate::io::{wav_bytes, write_safe};
use crate::lang::tr;
use crate::t;
use crate::voice::Sample;

type Out = *mut *mut c_void;
type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Stop = unsafe extern "system" fn() -> HRESULT;
type Make = unsafe extern "system" fn(Out) -> HRESULT;
type MakeBuffer = unsafe extern "system" fn(u32, Out) -> HRESULT;
type OpenReader = unsafe extern "system" fn(PCWSTR, *mut c_void, Out) -> HRESULT;
type OpenWriter = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, Out) -> HRESULT;

/// 320 кбит/с, лучшее качество MP3.
const MP3_BYTES: u32 = 40_000;
/// Дольше держать в памяти слишком тяжело.
const MAX_MINUTES: usize = 15;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// Функция из библиотеки Windows. `F` должен быть типом указателя на функцию.
unsafe fn find<F: Copy>(lib: HMODULE, name: PCSTR) -> Option<F> {
    assert_eq!(size_of::<F>(), size_of::<usize>());
    let f = unsafe { GetProcAddress(lib, name) }?;
    Some(unsafe { std::mem::transmute_copy(&f) })
}

fn take<T: Interface>(f: impl FnOnce(Out) -> HRESULT) -> Res<T> {
    let mut p = std::ptr::null_mut();
    f(&mut p).ok()?;
    if p.is_null() { Err(E_POINTER.into()) } else { Ok(unsafe { T::from_raw(p) }) }
}

struct Codecs {
    stop: Stop,
    media_type: Make,
    sample: Make,
    buffer: MakeBuffer,
    reader: OpenReader,
    writer: OpenWriter,
}

impl Codecs {
    fn open() -> Option<Self> {
        unsafe {
            let plat = LoadLibraryExW(w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let rw = LoadLibraryExW(w!("mfreadwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let start: Start = find(plat, s!("MFStartup"))?;
            let me = Self {
                stop: find(plat, s!("MFShutdown"))?,
                media_type: find(plat, s!("MFCreateMediaType"))?,
                sample: find(plat, s!("MFCreateSample"))?,
                buffer: find(plat, s!("MFCreateMemoryBuffer"))?,
                reader: find(rw, s!("MFCreateSourceReaderFromURL"))?,
                writer: find(rw, s!("MFCreateSinkWriterFromURL"))?,
            };
            start(MF_VERSION, MFSTARTUP_LITE).is_ok().then_some(me)
        }
    }

    fn kind(&self, format: &GUID, numbers: &[(GUID, u32)]) -> Res<IMFMediaType> {
        unsafe {
            let t: IMFMediaType = take(|p| (self.media_type)(p))?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, format)?;
            for (k, v) in numbers {
                t.SetUINT32(k, *v)?;
            }
            Ok(t)
        }
    }

    /// `pcm` это 16 бит стерео. `tick` получает долю готового и может прервать запись.
    fn write(&self, path: &Path, pcm: &[u8], sr: u32, tick: &dyn Fn(f32) -> bool) -> Res<bool> {
        unsafe {
            let name = HSTRING::from(path);
            let w: IMFSinkWriter = take(|p| (self.writer)(PCWSTR(name.as_ptr()), std::ptr::null_mut(), std::ptr::null_mut(), p))?;
            let common = [(MF_MT_AUDIO_SAMPLES_PER_SECOND, sr), (MF_MT_AUDIO_NUM_CHANNELS, 2)];
            let to = self.kind(&MFAudioFormat_MP3, &[common[0], common[1], (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MP3_BYTES), (MF_MT_AUDIO_BLOCK_ALIGNMENT, 1)])?;
            let from = [common[0], common[1], (MF_MT_AUDIO_BITS_PER_SAMPLE, 16), (MF_MT_AUDIO_BLOCK_ALIGNMENT, 4), (MF_MT_AUDIO_AVG_BYTES_PER_SECOND, sr * 4), (MF_MT_ALL_SAMPLES_INDEPENDENT, 1)];
            let from = self.kind(&MFAudioFormat_PCM, &from)?;
            let i = w.AddStream(&to)?;
            w.SetInputMediaType(i, &from, None)?;
            w.BeginWriting()?;
            let time = |bytes: usize| (bytes as i64 / 4) * 10_000_000 / sr as i64;
            let step = sr as usize * 4;
            for (k, c) in pcm.chunks(step).enumerate() {
                if !tick((k * step) as f32 / pcm.len() as f32) {
                    return Ok(false);
                }
                let b: IMFMediaBuffer = take(|p| (self.buffer)(c.len() as u32, p))?;
                let mut to = std::ptr::null_mut();
                b.Lock(&mut to, None, None)?;
                std::ptr::copy_nonoverlapping(c.as_ptr(), to, c.len());
                b.Unlock()?;
                b.SetCurrentLength(c.len() as u32)?;
                let x: IMFSample = take(|p| (self.sample)(p))?;
                x.AddBuffer(&b)?;
                x.SetSampleTime(time(k * step))?;
                x.SetSampleDuration(time(c.len()))?;
                w.WriteSample(i, &x)?;
            }
            w.Finalize()?;
            Ok(true)
        }
    }

    /// Пустой ответ значит, что файл слишком длинный.
    fn read(&self, path: &Path) -> Res<Option<Sample>> {
        unsafe {
            let name = HSTRING::from(path);
            let r: IMFSourceReader = take(|p| (self.reader)(PCWSTR(name.as_ptr()), std::ptr::null_mut(), p))?;
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            r.SetStreamSelection(AUDIO, true)?;
            let float = r.SetCurrentMediaType(AUDIO, None, &self.kind(&MFAudioFormat_Float, &[])?).is_ok();
            if !float {
                r.SetCurrentMediaType(AUDIO, None, &self.kind(&MFAudioFormat_PCM, &[(MF_MT_AUDIO_BITS_PER_SAMPLE, 16)])?)?;
            }
            let shape = || -> Res<(usize, u32)> {
                let t = r.GetCurrentMediaType(AUDIO)?;
                Ok((t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?.max(1) as usize, t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?.max(1)))
            };
            let (mut ch, sr) = shape()?;
            let mut out = Sample::new(sr as f32, vec![], vec![]);
            loop {
                let (mut flags, mut x) = (0u32, None);
                r.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut x))?;
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    ch = shape()?.0;
                }
                if let Some(x) = x {
                    let b = x.ConvertToContiguousBuffer()?;
                    let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                    b.Lock(&mut p, None, Some(&mut len))?;
                    let d = if p.is_null() { &[] } else { std::slice::from_raw_parts(p, len as usize) };
                    let w = if float { 4 } else { 2 };
                    let get = |b: &[u8]| {
                        let v = if float { f32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0 };
                        if v.is_finite() { v } else { 0.0 }
                    };
                    for f in d.chunks_exact(w * ch) {
                        let a = get(f);
                        out.l.push(a);
                        out.r.push(if ch > 1 { get(&f[w..]) } else { a });
                    }
                    b.Unlock()?;
                }
                if out.l.len() > sr as usize * 60 * MAX_MINUTES {
                    return Ok(None);
                }
                if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                    break;
                }
            }
            Ok(Some(out))
        }
    }
}

/// Кодекам нужен свой поток: в потоке окна Windows уже настроена иначе.
fn with<R: Send>(f: impl FnOnce(&Codecs) -> R + Send) -> Result<R, String> {
    let none = || tr("This Windows has no built-in MP3 support. WAV works").to_string();
    std::thread::scope(|sc| {
        let run = || unsafe {
            let ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let r = Codecs::open().map(|c| {
                let r = f(&c);
                let _ = (c.stop)();
                r
            });
            if ready {
                CoUninitialize();
            }
            r
        };
        sc.spawn(run).join().ok().flatten().ok_or_else(none)
    })
}

/// Пишет стерео в MP3. `tick` получает долю готового и может прервать запись, тогда ответ `false`.
pub fn write_mp3(path: &Path, data: &[f32], sr: u32, tick: &(dyn Fn(f32) -> bool + Sync)) -> Result<bool, String> {
    // Сжатие слегка поднимает пики, поэтому сверху остаётся запас в один децибел.
    let peak = data.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let g = if peak > 0.89 { 0.89 / peak } else { 1.0 };
    let quiet: Vec<f32> = data.iter().map(|x| x * g).collect();
    let pcm = wav_bytes(&quiet, sr);
    drop(quiet);
    let temp = std::env::temp_dir().join(format!("taktonia-{}-{:x}.mp3", std::process::id(), data.as_ptr() as usize));
    let done = with(|c| c.write(&temp, &pcm[44..], sr, tick)).and_then(|r| r.map_err(|e| t!("Could not write the MP3 file: {}", e.message())));
    let done = done.and_then(|ok| {
        if ok {
            let d = std::fs::read(&temp).map_err(|e| e.to_string())?;
            write_safe(path, &d)?;
        }
        Ok(ok)
    });
    let _ = std::fs::remove_file(&temp);
    done
}

/// Читает MP3, M4A, FLAC, WMA и всё, что умеет сама Windows.
pub fn read(path: &Path) -> Result<Sample, String> {
    let bad = || tr("This sound file could not be read. WAV, MP3, M4A and FLAC work").to_string();
    // Полный путь: короткий Windows искала бы в другой папке.
    let path = std::path::absolute(path).map_err(|_| bad())?;
    let mut x = with(|c| c.read(&path))?.map_err(|_| bad())?.ok_or_else(|| t!("The sound is longer than {} minutes, cut it first", MAX_MINUTES))?;
    // Сжатие добавляет в начало долю секунды тишины. Без неё звук встаёт точно в долю.
    let quiet = x.l.iter().zip(&x.r).take((x.sr * 0.06) as usize).take_while(|(a, b)| a.abs().max(b.abs()) < 1e-4).count();
    x.l.drain(..quiet);
    x.r.drain(..quiet);
    if x.l.len() < 8 {
        return Err(tr("The file is empty").into());
    }
    Ok(x)
}
