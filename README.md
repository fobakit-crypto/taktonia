# Taktonia

A free music studio for Windows. Real instruments, synthesizers, drums and effects are already inside, so there is nothing else to install.

[Download for Windows](../../releases/latest) · [На русском](README.ru.md)

![A phonk track being built: drums, bass, chords, melody](docs/demo.gif)

## What it does

- **Beat.** Click cells to make a rhythm. 20 kinds of drums in three kits.
- **Piano roll.** Hold the left button to paint a run of notes, use the right one to select. Or sing a melody into the microphone and get notes back. Lock to key keeps everything in tune.
- **Arrange.** Build a track from patterns. Drag along the ruler to repeat one piece while you work on it.
- **Voice.** Record with a count-in, keep several takes and use the best parts of each. Pitch correction is included.
- **Mixer.** 12 effects, groups, automation and automatic mixing.
- **About 80 instrument sounds.** Pianos, guitars, basses, strings, brass, saxophones, organs, choirs, bells and synthesizers.
- **Import and export.** Opens WAV, MP3, M4A, AAC, FLAC, WMA and MIDI. Saves WAV, MP3, MIDI and each instrument as its own file.
- **VST3 plugins**, both instruments and effects.

Basic mode is made for a first track. Advanced mode has the windows and shortcuts that FL Studio users already know.

The interface is in English, Russian, German and Spanish.

| Piano roll | Mixer |
| --- | --- |
| ![Piano roll](docs/piano-roll.png) | ![Mixer](docs/mixer.png) |

| Arrange | Advanced mode |
| --- | --- |
| ![Arrange](docs/arrange.png) | ![Advanced mode](docs/advanced.png) |

## Install

1. Download the zip from [Releases](../../releases/latest) and unpack it.
2. Run `Taktonia.exe`. It is one file and does not need installation.

Windows may show a blue "Windows protected your PC" window, because the program is not signed with a paid certificate. Click **More info**, then **Run anyway**.

You need 64-bit Windows 10 or 11. Projects and recordings are saved in `Music\Taktonia`. The program does not connect to the internet.

## Examples

The [examples](examples) folder has six finished tracks. Open them from the **File** menu or drop them onto the window.

## Known limits

- Humming to notes and microphone recording were tested with generated sound. A real voice in a noisy room may give wrong notes.
- VST3 hosting was tested with the plugin in `testplug`. Some commercial plugins may not work.
- Windows only.

If something breaks, please open an issue and say what you did just before it.

## Build from source

Install [Rust](https://rustup.rs) with the `x86_64-pc-windows-gnu` toolchain. Visual Studio is not needed.

1. Download `taktonia.bank` from [Releases](../../releases/latest) and put it into the `bank` folder.
2. Run this in the project folder:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

The result is `dist\Taktonia.exe`. Without `taktonia.bank` it still builds, but real instruments are silent.

To run the self-tests:

```powershell
Start-Process dist\Taktonia.exe -ArgumentList '--check' -Wait -RedirectStandardOutput check.txt
```

| Folder | What is inside |
| --- | --- |
| `src` | The program. Comments are in Russian |
| `src/lang.txt` | All interface texts, one line per text: English, Russian, German, Spanish |
| `tools/soundbank` | Builds `taktonia.bank` from the original sample libraries |
| `testplug` | A small VST3 plugin for testing |

## Licence

The code is under the [MIT licence](LICENSE). The sounds come from free libraries with their own licences, listed in [CREDITS.md](CREDITS.md). Licences of the Rust libraries are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

VST is a trademark of Steinberg Media Technologies GmbH. FL Studio is a trademark of Image-Line. Taktonia is not connected with either company.
