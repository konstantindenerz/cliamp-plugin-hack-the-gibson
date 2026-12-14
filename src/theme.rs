use Color::{Index, Rgb};
use cliamp_plugin::Value;

// Color tiers. A cell gets the color of the highest tier drawn into it.
// FAR..NEAR are the four distance shades of the tower color.
pub const GRID: u8 = 1;
pub const FAR: u8 = 2;
pub const NEAR: u8 = 5;
pub const LIT: u8 = 6;
pub const BEAT: u8 = 7;
pub const DROP: u8 = 8;
pub const HOT: u8 = 9;

pub const RESET: &str = "\x1b[0m";

// The [plugins.hack-the-gibson] section of config.toml. cliamp hands over
// every value as a string.
pub struct Config(Value);

impl From<Value> for Config {
    fn from(value: Value) -> Config {
        Config(value)
    }
}

impl Config {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0[key].as_str()
    }
}

// cliamp only strips a trailing "# comment" from quoted values, so config
// values are parsed by their leading part and the rest is ignored.
pub fn conf_num(config: &Config, key: &str, default: f64, lo: f64, hi: f64) -> f64 {
    let value = config.get(key).unwrap_or_default().trim_ascii_start();
    let (n, _) = leading(value, |c| c.is_ascii_digit() || c == '.');
    n.parse().unwrap_or(default).clamp(lo, hi)
}

// Splits text behind its leading chars of that kind.
pub fn leading(text: &str, kind: fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(|c| !kind(c)).unwrap_or(text.len()))
}

// The escape sequences of a theme. color is indexed by tier. The glass is a
// background color per cell: glass[level - 1] from thin to dense, glass_drop
// the same in the drop color. With glass_dots it's a dot pattern instead.
pub struct Colors {
    pub color: [String; HOT as usize + 1],
    pub glass: Vec<String>,
    pub glass_drop: Vec<String>,
    pub glass_on: bool,
    pub glass_dots: bool,
    pub glass_levels: usize,
    pub glass_gain: f64,
}

// Shades from far to near, as the share of the way from the background to
// the color, and the same for the densest glass.
const SHADES: [f64; 4] = [0.22, 0.42, 0.68, 1.0];
const GLASS_MAX: f64 = 0.5;

// 0xrrggbb or a palette index.
#[derive(Clone, Copy)]
enum Color {
    Rgb(u32),
    Index(u8),
}

pub struct Theme {
    pub name: &'static str,
    pub title: &'static str,
    tower: Color,
    glass: Option<Color>,
    floor: Color,
    beat: Color,
    drop: Option<Color>,
    hot: Color,
    back: u32,
}

// The themes, in the order the theme key cycles through. back is the
// terminal background the theme is made for. glass defaults to tower and
// drop to beat. Colors are hex, or palette indexes for "terminal". hackers
// is sampled from stills of the film; kode is the palette of the CSS demo.
pub static THEMES: [Theme; 7] = [
    Theme {
        name: "hackers",
        title: "Hackers",
        tower: Rgb(0x81e3e8),
        glass: Some(Rgb(0x50c3bc)),
        floor: Rgb(0x6a66b7),
        beat: Rgb(0xa054e2),
        drop: Some(Rgb(0xb75049)),
        hot: Rgb(0xe6fdff),
        back: 0x00020f,
    },
    Theme {
        name: "mechanoonna",
        title: "Mechanoonna",
        tower: Rgb(0xe7c07c),
        glass: None,
        floor: Rgb(0xc5564a),
        beat: Rgb(0xd94e38),
        drop: None,
        hot: Rgb(0xfff8e8),
        back: 0x1c1b19,
    },
    Theme {
        name: "tokyonight",
        title: "Tokyo Night",
        tower: Rgb(0x7dcfff),
        glass: None,
        floor: Rgb(0xbb9af7),
        beat: Rgb(0xf7768e),
        drop: None,
        hot: Rgb(0xe0af68),
        back: 0x1a1b26,
    },
    Theme {
        name: "catppuccin",
        title: "Catppuccin",
        tower: Rgb(0xcba6f7),
        glass: None,
        floor: Rgb(0x89b4fa),
        beat: Rgb(0xf38ba8),
        drop: None,
        hot: Rgb(0xf9e2af),
        back: 0x1e1e2e,
    },
    Theme {
        name: "gruvbox",
        title: "Gruvbox",
        tower: Rgb(0x8ec07c),
        glass: None,
        floor: Rgb(0x83a598),
        beat: Rgb(0xfe8019),
        drop: None,
        hot: Rgb(0xfabd2f),
        back: 0x282828,
    },
    Theme {
        name: "kode",
        title: "Kode",
        tower: Rgb(0x58c6a2),
        glass: None,
        floor: Rgb(0x9375ee),
        beat: Rgb(0xee75d2),
        drop: None,
        hot: Rgb(0xdeee75),
        back: 0x000000,
    },
    Theme {
        name: "terminal",
        title: "Terminal",
        tower: Index(6),
        glass: None,
        floor: Index(4),
        beat: Index(9),
        drop: None,
        hot: Index(11),
        back: 0x000000,
    },
];

// The theme of that exact name.
pub fn known(name: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|theme| theme.name == name)
}

// "Tokyo Night", "tokyo-night" and "tokyonight" all match, and so does a
// name with a suffix like "catppuccin-mocha". Without a match it returns the
// normalized name.
pub fn find_theme(name: &str) -> Result<&'static Theme, String> {
    let name = name.to_ascii_lowercase();
    let (name, _) = leading(&name, |c| {
        c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || "_-".contains(c)
    });
    let name: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    if let Some(theme) = known(&name) {
        return Ok(theme);
    }
    for theme in &THEMES {
        if theme.name.len() < name.len() && name.starts_with(theme.name) {
            return Ok(theme);
        }
    }
    Err(name)
}

fn hex_rgb(hex: u32) -> [f64; 3] {
    [hex >> 16, hex >> 8 & 255, hex & 255].map(|c| c as f64)
}

// SGR parameter for palette color n.
fn palette(n: u8, bg: bool) -> String {
    let layer = if bg { 10 } else { 0 };
    match n {
        0..8 => (30 + layer + n).to_string(),
        8..16 => (82 + layer + n).to_string(),
        _ => format!("{};5;{n}", 38 + layer),
    }
}

pub fn apply_theme(theme: &Theme, config: &Config) -> Colors {
    // A color key of the config, "#rrggbb" or a palette index. Returns None
    // for a color that isn't set there and is left to the theme.
    let read_color = |key: &str| {
        // Six hex digits are a color, with or without #. A number on its own
        // is a palette index.
        let value = config.get(key).unwrap_or_default().trim_ascii_start();
        let hex = value.strip_prefix('#').unwrap_or(value);
        let (hex, _) = leading(hex, |c| c.is_ascii_hexdigit());
        let (index, rest) = leading(value, |c| c.is_ascii_digit());
        if hex.len() == 6
            && let Ok(hex) = u32::from_str_radix(hex, 16)
        {
            Some(Rgb(hex))
        } else if !rest.starts_with(|c: char| c.is_ascii_hexdigit())
            && let Ok(index) = index.parse::<f64>()
        {
            Some(Index(f64::min(index, 255.0) as u8))
        } else {
            None
        }
    };

    // Shades are mixed from the background so that far towers fade into it.
    // That needs RGB, so a palette index for back is ignored.
    let back = match read_color("back") {
        Some(Rgb(back)) => hex_rgb(back),
        _ => hex_rgb(theme.back),
    };

    // Truecolor SGR parameter: c at shade, then lightened towards white.
    let rgb = |c: u32, shade: f64, white: f64, bg: bool| {
        let c = hex_rgb(c);
        let mut ch = [0; 3];
        for i in 0..3 {
            let v = back[i] + (c[i] - back[i]) * shade;
            ch[i] = (v + (255.0 - v) * white + 0.5).floor() as u8;
        }
        let layer = if bg { 48 } else { 38 };
        format!("{layer};2;{};{};{}", ch[0], ch[1], ch[2])
    };

    // Foreground sequence for step 1-4 (far to near) or 5 (highlight). A
    // palette color has no shades, so it goes faint, normal, bright. Every
    // sequence starts with 22 because the one before may have set bold or
    // faint.
    let fg = |c: Color, step: usize| match c {
        Rgb(c) => {
            let white = if step == 5 { 0.55 } else { 0.0 };
            format!(
                "\x1b[22;{}m",
                rgb(c, SHADES[usize::min(step, 4) - 1], white, false)
            )
        }
        Index(n) => {
            let weight = match step {
                1 | 2 => "22;2;",
                5 => "22;1;",
                _ => "22;",
            };
            let n = if step >= 4 && n < 8 { n + 8 } else { n };
            format!("\x1b[{weight}{}m", palette(n, false))
        }
    };

    let mut colors = Colors {
        color: Default::default(),
        glass: Vec::new(),
        glass_drop: Vec::new(),
        glass_on: false,
        glass_dots: false,
        glass_levels: 16,
        glass_gain: 1.0,
    };

    let tower = read_color("tower").unwrap_or(theme.tower);
    let ground = read_color("floor").unwrap_or(theme.floor);
    let beat = read_color("beat").unwrap_or(theme.beat);
    let drop = read_color("drop").or(theme.drop).unwrap_or(beat);
    colors.color[GRID as usize] = match ground {
        Rgb(c) => format!("\x1b[22;{}m", rgb(c, 0.6, 0.0, false)),
        Index(_) => fg(ground, 1),
    };
    for step in 1..=4 {
        colors.color[FAR as usize + step - 1] = fg(tower, step);
    }
    colors.color[LIT as usize] = fg(tower, 5);
    colors.color[BEAT as usize] = fg(beat, 4);
    colors.color[DROP as usize] = fg(drop, 4);
    colors.color[HOT as usize] = fg(read_color("hot").unwrap_or(theme.hot), 4);

    // glass = "off", "dots" or a color; the default is the tower color. Only
    // an RGB color can be shaded: a palette color gives one flat background,
    // and towers in a palette color get dots.
    let mode = config.get("glass").unwrap_or_default().trim_ascii_start();
    if mode.starts_with("off") {
        return colors;
    }
    colors.glass_on = true;
    let glass = read_color("glass").or(theme.glass);
    if mode.starts_with("dots") || glass.is_none() && matches!(tower, Index(_)) {
        colors.glass_dots = true;
        colors.glass_levels = 4;
        colors.glass_gain = 1.3;
        return colors;
    }
    let glass = match glass.unwrap_or(tower) {
        Rgb(glass) => glass,
        Index(n) => {
            colors.glass_levels = 1;
            colors.glass_gain = 2.0;
            colors.glass.push(format!("\x1b[{}m", palette(n, true)));
            colors.glass_drop = colors.glass.clone();
            return colors;
        }
    };
    for level in 1..=colors.glass_levels {
        let shade = GLASS_MAX * level as f64 / colors.glass_levels as f64;
        let tint = format!("\x1b[{}m", rgb(glass, shade, 0.0, true));
        colors.glass_drop.push(match drop {
            Rgb(drop) => format!("\x1b[{}m", rgb(drop, shade, 0.0, true)),
            Index(_) => tint.clone(),
        });
        colors.glass.push(tint);
    }
    colors
}
