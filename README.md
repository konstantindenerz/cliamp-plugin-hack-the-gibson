# cliamp-plugin-hack-the-gibson

https://github.com/user-attachments/assets/e8818aa9-448f-46e8-b510-f18d3923c872

A music visualizer plugin for [cliamp](https://github.com/bjarneo/cliamp): a flight through a city of glass towers, like the Gibson in Hackers (1995). Edges and code are drawn with Braille dots, the glass is a background tint behind them. All colors are configurable.

The camera flies low through the streets of an endless city and turns at crossings, one block per two beats (it just cruises when there is no beat). The city pulses with the music: on every beat the glass gets denser, the edges brighter, the towers jump and the picture zooms in a bit. The plugin tracks the tempo, so the pulse is on time even where it didn't catch the kick. On top of that:

- a kick sends a pulse of light down a street
- a snare runs a frame of light up or down the towers and lights the roof edges
- a hi-hat lights up lines of code
- a drop lifts the camera above the roofs for a moment
- every tower follows one band of the spectrum: it grows a bit and its glass gets denser while that band is loud

The scene is based on my CSS demo [Hack The Gibson](https://codepen.io/konstantindenerz/pen/poYmNxw).

## Requirements

- cliamp 3 or newer, which runs plugins as WebAssembly.
- A terminal font with the Braille block (U+2800 to U+28FF).
- A terminal with 24-bit color for the shades. The `terminal` theme gets by with the palette colors.

## Install

```sh
cliamp plugins install konstantindenerz/cliamp-plugin-hack-the-gibson
```

Start cliamp and press `v` until you get to `Hack the Gibson`, or pick it with `Ctrl+V`. `V` toggles full screen. To start with it, set `visualizer = "Hack the Gibson"` in `config.toml`.

The command installs `hack-the-gibson.wasm` from this repository, so you don't need Rust. To uninstall:

```sh
cliamp plugins remove hack-the-gibson
```

### cliamp 2

cliamp 2 runs Lua plugins, and there the same command installs `hack-the-gibson.lua`. That is version 0.2.0 of the plugin. It stays in the repository for as long as cliamp 2 is around, but it gets no new features. The tag gets you the same file even once it is gone from the repository:

```sh
cliamp plugins install konstantindenerz/cliamp-plugin-hack-the-gibson@v0.2.0
```

cliamp 3 ignores the Lua file. After the update, run the install command again. Your settings and the theme you picked carry over, and you can delete `~/.config/cliamp/plugins/hack-the-gibson.lua`.

## Themes

Terminal colors have no shades, and the towers need them: far ones fade out and the glass is a tint. So the plugin brings its own themes.

`Ctrl+T` switches to the next theme. The status bar shows its name and the choice is remembered. The key also shows up in the `Ctrl+K` list. It only works while the Gibson is on screen, so other visualizers can use the same key.

| Theme         |                                               |
| ------------- | --------------------------------------------- |
| `hackers`     | ![hackers](assets/themes/hackers.png)         |
| `mechanoonna` | ![mechanoonna](assets/themes/mechanoonna.png) |
| `tokyo-night` | ![tokyo-night](assets/themes/tokyo-night.png) |
| `catppuccin`  | ![catppuccin](assets/themes/catppuccin.png)   |
| `gruvbox`     | ![gruvbox](assets/themes/gruvbox.png)         |
| `kode`        | ![kode](assets/themes/kode.png)               |

`hackers` is the default. It is modeled on the Gibson from the film, which was a physical model: perspex blocks with text on cels, shot with a motion control camera at Pinewood. Pale cyan text on teal glass, blue-violet traces on the ground, violet bars, white pulses, and the towers turn red when the virus hits (that's the drop here). The colors are sampled from film stills, so they are close but not exact.

`mechanoonna` has the amber and red of the Ghostty theme [Mechanoonna](https://github.com/HANCORE-linux/omarchy-mechanoonna-theme). `catppuccin` is Mocha, `gruvbox` is the dark variant, `kode` has the colors of the CSS demo. There is a seventh theme, `terminal`, which uses cyan, blue, red and yellow of the terminal palette. See [Configuration](#configuration) for what you lose with that.

You can also set the theme in `~/.config/cliamp/config.toml`:

```toml
[plugins.hack-the-gibson]
theme = "tokyo-night"
```

Spelling is flexible: `Tokyo Night`, `tokyo_night` and `tokyonight` all work, as do `catppuccin-mocha` and `gruvbox-dark`. An unknown name gives you the default theme and a warning in `~/.config/cliamp/plugins.log`. Between the key and the config, whichever you changed last wins: a theme picked with the key sticks until you edit `theme` in the config.

From a shell, `cliamp plugins call hack-the-gibson theme tokyo-night` switches the theme in the running player. Without a name it lists the themes.

The key needs the `keymap` permission, which `cliamp plugins install` and `cliamp plugins trust` show you. It is the only permission the plugin asks for.

## Configuration

Nothing is required. `cliamp setup hack-the-gibson` has a form for the theme, its key, the speed and the pulse. These are the optional keys of `config.toml` with their defaults:

```toml
[plugins.hack-the-gibson]
theme = "hackers"
# Key that switches the theme, "off" for none.
theme_key = "ctrl+t"
# Flight speed: 0.5 is half, 2 is double. Range 0.25 to 2.
speed = 1
# How strongly the city pulses on the beat: 0 is off, 2 is double. Range 0 to 2.
pulse = 1
```

To build your own theme, override any of these. Each key replaces that color of the theme; the values here are the ones of `hackers`. A theme without `drop` or `glass` uses `beat` and `tower` for them.

```toml
[plugins.hack-the-gibson]
tower = "#81e3e8" # towers and their code
floor = "#6a66b7" # grid on the ground
beat = "#a054e2"  # frames of light on a snare
hot = "#e6fdff"   # heads of the kick pulses
back = "#00020f"  # terminal background
drop = "#b75049"  # towers and glass during a drop
glass = "#50c3bc" # the glass
```

Set `back` to your terminal background. Far towers fade into it, and the glass is a background color somewhere between it and the tower color. If it doesn't match, the far towers and the thin glass stand out as dark or bright cells.

The `#` of a color may be left out. A color can also be a palette index (0-255) instead of `#rrggbb`. That's what the `terminal` theme uses. Such a color follows your terminal theme, but it can't be shaded: towers are faint in the distance and switch to the bright variant up close (14 for 6), and their glass is a dot pattern.

`glass` takes a few more values: `"dots"` forces the dot pattern for any tower color, `"off"` turns the glass off, `"#rrggbb"` gives the glass a different color than the towers, and a palette index gives one flat background color.

## Notes

- The tempo comes from how the whole spectrum rises and falls, not only from the kicks, so it also works for breakbeats and tracks without drums. The bands can't tell a beat from half or double of it, so the plugin picks the one between 85 and 170 BPM. For calm music (next to nothing above 6 kHz, like lo-fi) it picks the one between 55 and 110 BPM, so lo-fi flies slowly. `speed` scales the flight for all music.
- Kick, snare and hi-hat are detected from 10 bands at 20 Hz. That's not enough to separate everything: the body of a snare looks like a kick, so a snare also sends a pulse down the street, and a track without a snare still gets a frame of light now and then from whatever else moves in the mids.
- cliamp gives a plugin 50 ms per frame. A full-screen frame at 140x40 takes less than a millisecond on an Apple M-series CPU. If frames get slow anyway, the plugin draws less of the distance to keep up.
- A low panel only shows the nearby towers. It looks best in full screen.
- When playback is paused the camera eases to a stop. Silence stops it too.

## Development

The plugin is a Rust crate that compiles to WebAssembly. Besides Rust you need the CLI of cliamp 3, which puts `plugin.json` and `setup.json` into the `.wasm` file:

```sh
make check    # tests, then build hack-the-gibson.wasm and run it in the diagnostic host of cliamp
make install
```

rustup installs the toolchain and the WebAssembly target that `rust-toolchain.toml` names.

`hack-the-gibson.wasm` in the repository root is the file `cliamp plugins install` downloads, so it is committed with every release. cliamp wants a new approval for every new build. `sdk/` is the Rust SDK that `cliamp plugins new` generates. Errors end up in `~/.config/cliamp/plugins.log`.

The tests run the plugin natively against a fake of the cliamp host:

```sh
cargo test
```

`tests/data/bands` contains what cliamp's spectrum analysis makes of synthetic drum tracks: the bands for each tick and the times of the drum hits. The tests check that the plugin finds the drums and the tempo in them. `probe` recorded them. It mixes the tracks and runs them through cliamp's analysis. It needs a checkout of cliamp next to this repo (see its `go.mod`):

```sh
cd probe
go run . ../tests/data/bands    # re-record the bands
go run . -pcm music bands       # your own music: music/*.f32, mono, 44.1 kHz
```

`ffmpeg -i song.mp3 -ac 1 -ar 44100 -f f32le music/song.f32` makes such a file. `cargo test report -- --ignored --nocapture` prints how many hits the plugin finds in each track, and `BANDS=probe/bands` points it at your own.

After a change that is supposed to alter the picture, `UPDATE=1 cargo test frames` re-records the frame hashes in `tests/data/frames.txt`. The plugin takes sine, exponential and the like from the `libm` crate instead of the system, so the hashes are the same on every CPU and in the Wasm build. `SHOTS=/tmp/shots cargo test shots -- --ignored` writes a few frames as PNGs so you can look at them without cliamp. `THEMES=assets/themes cargo test gallery -- --ignored` regenerates the theme screenshots.

## License

MIT
