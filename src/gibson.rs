use crate::draw::{Canvas, MAX_LOD};
use crate::state::{BANDS, NEVER, State, TICK};
use crate::theme::{self, Colors, Config, THEMES, Theme};
use cliamp_plugin::Value;

pub const FRAME: f64 = 0.05; // assumed time between two frames when the clock is no help
const MAX_GAP: f64 = 0.25; // a longer wait than this is a break, not a slow frame
const MAX_STEPS: usize = 8; // a slow frame is made up for, up to 200 ms
const DRAW_GAP: f64 = 0.04; // s between two draws while music plays

// cliamp gives a frame 50 ms and closes the plugin if it takes longer. Two
// draws in a row slower than SLOW drop a level of detail, a draw faster than
// SWIFT brings one back.
const SLOW: f64 = 0.03;
const SWIFT: f64 = 0.012;

// What the plugin asks of cliamp. The tests bring their own.
pub trait Host {
    fn now(&mut self) -> f64; // s
    fn recall(&mut self, key: &str) -> Value;
    fn remember(&mut self, key: &str, value: &str);
    fn forget(&mut self);
    fn bind(&mut self, key: &str, about: &str) -> Result<(), String>;
    fn say(&mut self, text: &str);
    fn warn(&mut self, text: &str);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

pub struct Gibson {
    pub status: Status,
    pub s: State,
    pub canvas: Canvas,
    config: Config,
    colors: Colors,

    // The theme key saves its pick in the store, together with the theme the
    // config named at that time. On the next start the pick wins as long as
    // the config still names the same theme, so whichever changed last
    // counts.
    theme: &'static Theme,
    cfg_theme: String,

    // Time of the last render. Other visualizers bind the same key, so it
    // only counts while the Gibson is on screen. leave runs when cliamp
    // switches to another visualizer and clears it.
    shown_at: f64,

    last_at: Option<f64>,
    last_frame: Option<u64>,
    backlog: f64,
    text: Option<String>, // the last frame drawn
    text_rows: usize,
    text_cols: usize,
    dirty: bool,
    drawn_at: f64,
    slow_draws: u32,
}

impl Gibson {
    pub fn new(host: &mut impl Host, config: Config) -> Gibson {
        let cfg_theme = config.get("theme").unwrap_or_default().to_string();
        let mut theme = &THEMES[0];
        let saved = host.recall("theme");
        if let Some(pick) = saved.as_str().and_then(theme::known)
            && host.recall("config").as_str() == Some(&cfg_theme)
        {
            theme = pick;
        } else {
            if !saved.is_null() {
                // The config changed since. Drop the pick, or it comes back
                // when the config is set back to the old theme.
                host.forget();
            }
            match theme::find_theme(&cfg_theme) {
                Ok(found) => theme = found,
                Err(unknown) if !unknown.is_empty() => {
                    host.warn(&format!("unknown theme {unknown}, using {}", theme.name));
                }
                Err(_) => {}
            }
        }

        // theme_key = "off" leaves the key unbound. The key is the first
        // word, so a comment after it is dropped and "ctrl+]" stays whole.
        let key = config.get("theme_key").unwrap_or("ctrl+t");
        let key = key.trim_ascii_start().to_ascii_lowercase();
        let (key, _) = theme::leading(&key, |c| !c.is_ascii_whitespace());
        if !key.is_empty()
            && key != "off"
            && let Err(err) = host.bind(key, "Next theme")
        {
            host.warn(&format!("can't bind {key}: {err}"));
        }

        let s = State::new(theme::conf_num(&config, "speed", 1.0, 0.25, 2.0));
        let canvas = Canvas::new(theme::conf_num(&config, "pulse", 1.0, 0.0, 2.0));
        let colors = theme::apply_theme(theme, &config);
        Gibson {
            status: Status::Playing,
            s,
            canvas,
            config,
            colors,
            theme,
            cfg_theme,
            shown_at: NEVER,
            last_at: None,
            last_frame: None,
            backlog: 0.0,
            text: None,
            text_rows: 0,
            text_cols: 0,
            dirty: true,
            drawn_at: 0.0,
            slow_draws: 0,
        }
    }

    fn set_theme(&mut self, host: &mut impl Host, theme: &'static Theme) {
        self.theme = theme;
        self.colors = theme::apply_theme(theme, &self.config);
        self.text = None;
        host.remember("theme", theme.name);
        host.remember("config", &self.cfg_theme);
        host.say(&format!("Hack the Gibson: {}", theme.title));
    }

    pub fn next_theme(&mut self, host: &mut impl Host) {
        // A paused or stopped player renders every 1.5 s.
        if host.now() - self.shown_at > 3.0 {
            return;
        }
        if let Some(i) = THEMES.iter().position(|one| one.name == self.theme.name) {
            self.set_theme(host, &THEMES[(i + 1) % THEMES.len()]);
        }
    }

    // cliamp plugins call hack-the-gibson theme [name]. The shell splits
    // "Tokyo Night" into two arguments.
    pub fn theme_command(&mut self, host: &mut impl Host, args: &[&str]) -> String {
        match theme::find_theme(&args.join(" ")) {
            Ok(theme) => {
                self.set_theme(host, theme);
                theme.title.to_string()
            }
            Err(_) => {
                let lines: Vec<String> = THEMES
                    .iter()
                    .map(|known| {
                        let mark = if known.name == self.theme.name {
                            "* "
                        } else {
                            "  "
                        };
                        format!("{mark}{}", known.title)
                    })
                    .collect();
                lines.join("\n")
            }
        }
    }

    pub fn init(&mut self) {
        self.s.reset();
        self.last_at = None;
        self.last_frame = None;
        self.backlog = 0.0;
        self.dirty = true;
    }

    pub fn leave(&mut self) {
        self.shown_at = NEVER;
    }

    pub fn render(
        &mut self,
        host: &mut impl Host,
        bands: &[f64; BANDS],
        frame: u64,
        rows: usize,
        cols: usize,
    ) -> &str {
        if rows == 0 || cols == 0 {
            return "";
        }

        let now = host.now();
        self.shown_at = now;
        let moving = self.s.speed != 0.0;
        if self.status == Status::Stopped {
            self.dirty |= moving;
            self.s.speed = 0.0;
            self.s.playing = false;
            self.last_at = None;
            self.s.quiet = f64::INFINITY; // whatever plays next is another track
        } else if self.status == Status::Paused || self.last_frame != Some(frame) {
            // cliamp also renders between its ticks, on a key press for
            // example. The bands are only new when the frame number is. A
            // pause holds the frame number.
            // The clock of cliamp counts whole milliseconds, so two renders
            // can share one. That is no time, not a break.
            let mut dt = self.last_at.map_or(FRAME, |at| now - at);
            let mut missed = 0.0;
            if dt < 0.0 || dt > MAX_GAP {
                if self.status == Status::Paused {
                    // cliamp slows its ticks down in a pause, before the
                    // camera has come to rest.
                    self.s.speed = 0.0;
                } else if self.s.playing && dt > MAX_GAP {
                    // After a pause nothing was missed: the music stood
                    // still.
                    missed = dt - FRAME;
                }
                dt = FRAME;
                self.s.playing = false;
            }
            self.last_at = Some(now);
            self.last_frame = Some(frame);
            self.backlog += dt;
            let steps = usize::min(MAX_STEPS, ((self.backlog + 1e-6) / TICK).floor() as usize);
            self.backlog -= steps as f64 * TICK;
            if self.backlog > TICK {
                self.backlog = 0.0;
            }
            if self.status == Status::Paused {
                for _ in 0..steps {
                    self.s.rest();
                }
            } else if steps > 0 {
                self.s.play(bands, steps, missed);
            }
            self.dirty |= steps > 0 && (moving || self.status != Status::Paused);
        }

        if rows != self.text_rows || cols != self.text_cols {
            self.canvas.resize(rows, cols);
            self.text = None;
            self.text_rows = rows;
            self.text_cols = cols;
        }
        // cliamp shows 20 frames a second, so drawing more often is wasted.
        if self.text.is_none()
            || self.dirty && (now - self.drawn_at > DRAW_GAP || self.status != Status::Playing)
        {
            self.text = Some(self.canvas.draw(&self.s, &self.colors));
            let took = host.now() - now;
            self.slow_draws = if took > SLOW { self.slow_draws + 1 } else { 0 };
            if self.slow_draws > 1 && self.canvas.lod < MAX_LOD {
                self.canvas.lod += 1;
                self.slow_draws = 0;
            } else if took < SWIFT && self.canvas.lod > 1 {
                self.canvas.lod -= 1;
            }
            self.dirty = false;
            self.drawn_at = now;
        }
        self.text.as_deref().expect("drawn above")
    }
}
