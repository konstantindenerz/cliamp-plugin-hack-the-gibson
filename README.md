# cliamp-plugin-hack-the-gibson

A music visualizer for [cliamp](https://github.com/bjarneo/cliamp): a flight through a city of glass towers, like the Gibson in Hackers (1995), drawn with Braille dots.

https://github.com/user-attachments/assets/e8818aa9-448f-46e8-b510-f18d3923c872

The scene is based on my CSS demo [Hack The Gibson](https://codepen.io/konstantindenerz/pen/poYmNxw).

## Features

- The camera flies low through the streets of an endless city and turns at crossings, one block per two beats
- The city pulses on every beat
- A kick sends a pulse of light down a street
- A snare runs a frame of light up or down the towers
- A hi-hat lights up lines of code
- A drop lifts the camera above the roofs for a moment
- Every tower follows one band of the spectrum
- 7 themes, or your own colors

## Requirements

- cliamp 3 or newer
- A font with Braille characters
- A terminal with true color (the `terminal` theme gets by with the palette colors)

## Install

```sh
cliamp plugins install konstantindenerz/cliamp-plugin-hack-the-gibson
```

This downloads the prebuilt `hack-the-gibson.wasm`, no Rust needed. Remove it with `cliamp plugins remove hack-the-gibson`.

cliamp 2 runs Lua plugins. For it there is version 0.2.0, which gets no new features:

```sh
cliamp plugins install konstantindenerz/cliamp-plugin-hack-the-gibson@v0.2.0
```

## Usage

| Key      | Action                       |
| -------- | ---------------------------- |
| `v`      | Next visualizer              |
| `Ctrl+V` | Pick a visualizer            |
| `V`      | Full screen                  |
| `Ctrl+T` | Next theme, while it's shown |

Press `v` until you get to `Hack the Gibson`. A low panel only shows the nearby towers, so it looks best in full screen. To start with it, set `visualizer = "Hack the Gibson"` in `~/.config/cliamp/config.toml`.

`Ctrl+T` needs the `keymap` permission, which cliamp asks you about on install. It's the only one the plugin uses.

## Themes

| `hackers` | `mechanoonna` | `tokyo-night` |
| --- | --- | --- |
| ![hackers](assets/themes/hackers.png) | ![mechanoonna](assets/themes/mechanoonna.png) | ![tokyo-night](assets/themes/tokyo-night.png) |
| **`catppuccin`** | **`gruvbox`** | **`kode`** |
| ![catppuccin](assets/themes/catppuccin.png) | ![gruvbox](assets/themes/gruvbox.png) | ![kode](assets/themes/kode.png) |

`hackers` is the default. Its colors are sampled from film stills, so they are close but not exact. In the film the towers turn red when the virus hits, that's the drop here.

`mechanoonna` has the amber and red of the Ghostty theme [Mechanoonna](https://github.com/HANCORE-linux/omarchy-mechanoonna-theme), `kode` has the colors of the CSS demo. There is a seventh theme, `terminal`, which uses cyan, blue, red and yellow of the terminal palette. Those can't be shaded, so far towers are faint and the glass is a dot pattern.

## Configuration

Run `cliamp setup hack-the-gibson`, or edit `~/.config/cliamp/config.toml`:

```toml
[plugins.hack-the-gibson]
theme = "hackers"
theme_key = "ctrl+t"  # "off" to disable
speed = 1             # flight speed, 0.25 to 2
pulse = 1             # beat reaction, 0 to 2
```

<details>
<summary>Custom colors</summary>

Any of these override the theme. The values are the ones of `hackers`.

```toml
[plugins.hack-the-gibson]
tower = "#81e3e8"  # towers and their code
floor = "#6a66b7"  # grid on the ground
beat = "#a054e2"   # frames of light on a snare
hot = "#e6fdff"    # heads of the kick pulses
back = "#00020f"   # terminal background
drop = "#b75049"   # towers and glass during a drop
glass = "#50c3bc"  # the glass, "dots" or "off" also work
```

Set `back` to your terminal background, far towers and the glass fade into it. A color can also be a palette index (0-255).

</details>

## Building

You need Rust and the cliamp 3 CLI.

```sh
cargo test
make check     # tests, build hack-the-gibson.wasm, run it in the cliamp test host
make install
```

Errors go to `~/.config/cliamp/plugins.log`.

## License

MIT
