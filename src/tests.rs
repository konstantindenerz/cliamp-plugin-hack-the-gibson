// The tests run the plugin against a fake cliamp.
use crate::draw::{DOT, MAX_LOD};
use crate::gibson::{Gibson, Host, Status};
use crate::music::TURN_GAP;
use crate::state::{BANDS, BLOCK, HALF};
use crate::theme::Config;
use Status::{Paused, Playing, Stopped};
use cliamp_plugin::{Frame, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, SQRT_2};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{array, env, iter, thread};

const GOLDEN: &str = "tests/data/frames.txt";
const TICK: f64 = 0.05; // seconds per cliamp tick

// Fake is a fake cliamp.
#[derive(Default)]
struct Fake {
    clock: f64, // s
    // What the clock moves on every look at it. 0 in all tests but one, so
    // it only moves when the test moves it, also during a draw.
    lag: f64,
    store: HashMap<String, Value>, // survives a restart
    said: Vec<String>,             // status messages
    warned: Vec<String>,           // warnings in the log
    keys: HashMap<String, String>, // bound keys and their descriptions
    taken: Vec<String>,            // keys cliamp reserves for itself
}

impl Host for Fake {
    fn now(&mut self) -> f64 {
        self.clock += self.lag;
        self.clock
    }

    fn recall(&mut self, key: &str) -> Value {
        self.store.get(key).cloned().unwrap_or(Value::Null)
    }

    fn remember(&mut self, key: &str, value: &str) {
        self.store.insert(key.to_string(), json!(value));
    }

    fn forget(&mut self) {
        self.store.clear();
    }

    // Like cliamp it lowercases the key and refuses reserved ones.
    fn bind(&mut self, key: &str, about: &str) -> Result<(), String> {
        let key = key.trim().to_lowercase();
        if self.taken.contains(&key) {
            return Err(format!("key reserved by cliamp: {key}"));
        }
        self.keys.insert(key, about.to_string());
        Ok(())
    }

    fn say(&mut self, text: &str) {
        self.said.push(text.to_string());
    }

    fn warn(&mut self, text: &str) {
        self.warned.push(text.to_string());
    }
}

// Harness is the plugin loaded into a fake cliamp.
struct Harness {
    host: Fake,
    gibson: Gibson,
    frame: u64,
}

// load starts the plugin with an empty store. config is its section of
// config.toml.
fn load(config: Value) -> Harness {
    start(config, HashMap::new(), &[])
}

// start loads the plugin the way cliamp does on startup. store is what
// earlier runs left behind, taken are the keys cliamp reserves for itself.
fn start(config: Value, store: HashMap<String, Value>, taken: &[&str]) -> Harness {
    let mut host = Fake {
        store,
        taken: taken.iter().map(|key| key.to_string()).collect(),
        ..Fake::default()
    };
    let gibson = Gibson::new(&mut host, Config::from(config));
    Harness {
        host,
        gibson,
        frame: 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    last_kick: f64,
    beat: f64,
    confidence: f64,
    speed: f64,
    travel: f64,
    dir: usize,
}

impl Harness {
    fn draw(&mut self, bands: [f64; BANDS], rows: usize, cols: usize) -> String {
        self.gibson
            .render(&mut self.host, &bands, self.frame, rows, cols)
            .to_string()
    }

    // tick advances the clock by dt and renders. Like in cliamp, the frame
    // number goes up unless playback is paused.
    fn tick(&mut self, bands: [f64; BANDS], rows: usize, cols: usize, dt: f64) -> String {
        self.host.clock += dt;
        if self.gibson.status != Paused {
            self.frame += 1;
        }
        self.draw(bands, rows, cols)
    }

    // press triggers a key. Like cliamp it only delivers the keys the plugin
    // bound.
    fn press(&mut self, key: &str) {
        let bound = &self.host.keys;
        assert!(
            bound.contains_key(key),
            "key {key:?} is not bound; bound: {bound:?}"
        );
        self.gibson.next_theme(&mut self.host);
    }

    // call runs a command of the plugin, like `cliamp plugins call`.
    fn call(&mut self, name: &str, args: &[&str]) -> String {
        assert!(name == "theme", "no command {name:?}");
        self.gibson.theme_command(&mut self.host, args)
    }

    // restart calls init, as cliamp does when the visualizer is selected again.
    fn restart(&mut self) {
        self.gibson.init();
    }

    // leave is what cliamp does when it switches to another visualizer.
    fn leave(&mut self) {
        self.gibson.leave();
    }

    fn flight(&self) -> Flight {
        let s = &self.gibson.s;
        Flight {
            last_kick: s.last_kick,
            beat: s.beat,
            confidence: s.confidence,
            speed: s.speed,
            travel: s.travel,
            dir: s.dir,
        }
    }

    // Position, then yaw, pitch and roll.
    fn camera(&self) -> (f64, f64, f64, f64, f64, f64) {
        self.gibson.s.camera()
    }

    // hits returns what changes with every kick, snare and hi-hat.
    fn hits(&self) -> [f64; 3] {
        let s = &self.gibson.s;
        [s.pulse_count as f64, s.scan_at, s.hat_count as f64]
    }
}

// music fakes the bands of a track at time sec: a kick on every beat, a
// snare on every other one, hats on the off-eighths. gain scales all of it.
//
// It sticks to libm, like the plugin: the golden frames depend on these
// numbers, and the float methods of std differ from one platform to the
// next.
fn music(bpm: f64, sec: f64, gain: f64) -> [f64; BANDS] {
    let beat = 60.0 / bpm;
    let since = |period: f64, offset: f64| libm::fmod(sec - offset + 100.0 * period, period);
    let kick = libm::exp(-since(beat, 0.0) / 0.08);
    let snare = libm::exp(-since(2.0 * beat, beat) / 0.06);
    let hat = libm::exp(-since(beat / 2.0, beat / 4.0) / 0.03);
    let swing = 0.85 + 0.15 * libm::sin(sec * 0.3);
    let tilt = 0.5 + 0.5 * libm::sin(sec * 0.11);
    let mut bands = [0.0; BANDS];
    for (i, band) in bands.iter_mut().enumerate() {
        let level = match i {
            0..3 => 0.3 + 0.55 * kick,
            3..6 => 0.25 + 0.5 * snare,
            _ => 0.15 + 0.2 * tilt + 0.45 * hat,
        };
        *band = f64::min(1.0, level * swing * gain);
    }
    bands
}

// plain returns a frame without its color codes.
fn plain(out: &str) -> String {
    let mut text = String::new();
    let mut rest = out;
    while let Some((before, after)) = rest.split_once("\x1b[") {
        text.push_str(before);
        let code = after.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';');
        rest = match code.strip_prefix('m') {
            Some(behind) => behind,
            None => {
                text.push('\x1b');
                after
            }
        };
    }
    text + rest
}

// check_frame fails unless out is rows lines of cols Braille cells with
// nothing but color codes in between.
fn check_frame(out: &str, rows: usize, cols: usize) {
    let text = plain(out);
    let lines: Vec<&str> = text.split('\n').collect();
    assert!(lines.len() == rows, "{} lines, want {rows}", lines.len());
    for line in lines {
        let cells = line.chars().count();
        assert!(cells == cols, "line has {cells} cells, want {cols}");
        for cell in line.chars() {
            assert!(
                ('\u{2800}'..='\u{28FF}').contains(&cell),
                "{cell:?} in the frame, want only Braille"
            );
        }
    }
}

#[test]
fn registers() {
    let meta: Value = include_str!("../plugin.json").parse().unwrap();
    for (key, want) in [("name", "Hack the Gibson"), ("id", "hack-the-gibson")] {
        assert_eq!(meta[key], want, "{key}");
    }
    assert_eq!(meta["visualizer"], true, "visualizer");
    // The crate and the manifest each name the version.
    assert_eq!(meta["version"], env!("CARGO_PKG_VERSION"), "version");
    // keymap is for the theme key. Nothing else should be requested.
    let permissions = &meta["permissions"];
    assert_eq!(
        *permissions,
        json!(["keymap"]),
        "permissions = {permissions}, want only keymap"
    );
    let commands = &meta["commands"];
    assert!(
        commands.as_array().unwrap().contains(&json!("theme")),
        "commands = {commands}, want theme among them"
    );
}

// The entry points, without a cliamp behind them: every host call fails, as
// most of them do in the diagnostic host.
#[test]
fn entry_points() {
    fn frame(number: u64, bands: &[f32]) -> Frame {
        Frame {
            rows: 10,
            cols: 80,
            number,
            bands: bands.to_vec(),
        }
    }
    fn text(out: Vec<u8>) -> String {
        String::from_utf8(out).unwrap()
    }
    // The plugin lives in its thread, so a new thread is a new instance.
    fn played(bands: Vec<f32>) -> String {
        let run = move || {
            let mut out = String::new();
            for number in 1..=40 {
                out = text(crate::draw(&frame(number, &bands)));
            }
            out
        };
        thread::spawn(run).join().unwrap()
    }

    // A frame may be the first call.
    check_frame(&text(crate::draw(&frame(1, &[0.5; BANDS]))), 10, 80);
    let init = crate::handle("vis.init", &json!({"rows": 10, "cols": 80}));
    assert_eq!(init, Ok(Value::Null), "vis.init");
    check_frame(&text(crate::draw(&frame(2, &[]))), 10, 80);

    let theme = |args: Value| crate::handle("command.theme", &args);
    assert_eq!(theme(json!(["tokyo", "night"])), Ok(json!("Tokyo Night")));
    crate::handle("key", &json!({"key": "ctrl+t"})).unwrap();
    let list = theme(json!([])).unwrap();
    let list = list.as_str().unwrap();
    assert!(list.contains("* Catppuccin"), "after the key:\n{list}");
    // Not while another visualizer is on screen.
    crate::handle("vis.destroy", &Value::Null).unwrap();
    crate::handle("key", &json!({"key": "ctrl+t"})).unwrap();
    let list = theme(json!([])).unwrap();
    let list = list.as_str().unwrap();
    assert!(list.contains("* Catppuccin"), "after leaving:\n{list}");

    let paused = crate::handle("playback.state", &json!({"status": "paused"}));
    assert_eq!(paused, Ok(Value::Null), "playback.state");
    let other = crate::handle("track.change", &json!({"title": "x"}));
    assert_eq!(other, Ok(Value::Null), "an event the plugin has no use for");

    // A band that is no number counts as silent.
    let mut bands = vec![0.6_f32; BANDS];
    bands[3] = 0.0;
    let silent = played(bands.clone());
    bands[3] = f32::NAN;
    assert!(played(bands) == silent, "a NaN band changes the frame");
}

#[test]
fn fits_panel() {
    for (cols, rows) in [
        (1, 1),
        (2, 1),
        (3, 2),
        (13, 3),
        (40, 1),
        (76, 7),
        (140, 40),
        (300, 90),
    ] {
        let mut h = load(json!({}));
        for i in 0..60 {
            let out = h.tick(music(128.0, i as f64 * TICK, 1.0), rows, cols, TICK);
            check_frame(&out, rows, cols);
        }
    }
}

struct Step {
    status: Status,
    bands: [f64; BANDS],
}

// run turns the parts of a track into one step per cliamp tick. A part is
// its length in seconds, the status of the player and the gain of the music.
fn run(parts: &[(f64, Status, f64)]) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut sec = 0.0;
    for &(secs, status, gain) in parts {
        let end = sec + secs;
        while sec < end - 1e-9 {
            let mut bands = [0.0; BANDS];
            if status == Playing {
                bands = music(128.0, sec, gain);
            }
            steps.push(Step { status, bands });
            sec += TICK;
        }
    }
    steps
}

// scenes are short runs that together exercise every effect.
fn scenes() -> BTreeMap<&'static str, Vec<Step>> {
    BTreeMap::from([
        ("silence", run(&[(1.0, Playing, 0.0)])),
        ("music", run(&[(15.0, Playing, 1.0)])),
        ("drop", run(&[(6.0, Playing, 0.25), (6.0, Playing, 1.0)])),
        (
            "breaks",
            run(&[
                (5.0, Playing, 1.0),
                (1.5, Paused, 0.0),
                (3.0, Playing, 1.0),
                (1.0, Stopped, 0.0),
                (3.0, Playing, 1.0),
                (1.5, Playing, 0.0),
                (2.0, Playing, 1.0),
            ]),
        ),
    ])
}

// Golden test: one hash per scene and panel size. Run with UPDATE=1 after a
// change that is meant to alter the picture.
#[test]
fn frames() {
    let update = env::var_os("UPDATE").is_some();
    let golden = fs::read_to_string(GOLDEN).unwrap_or_default();
    let want: HashMap<&str, &str> = golden
        .lines()
        .filter_map(|line| line.split_once(": "))
        .collect();

    let mut recorded = String::new();
    let mut wrong = String::new();
    for (name, steps) in scenes() {
        for (cols, rows) in [(13, 3), (40, 1), (76, 7), (140, 40)] {
            let key = format!("{name} {cols}x{rows}");
            let mut h = load(json!({}));
            // FNV-1a over the frames, each followed by a 0.
            let mut sum: u64 = 0xcbf29ce484222325;
            for s in &steps {
                h.gibson.status = s.status;
                let out = h.tick(s.bands, rows, cols, TICK);
                for byte in out.bytes().chain(iter::once(0)) {
                    sum = (sum ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                }
            }
            let got = format!("{sum:016x}");
            writeln!(recorded, "{key}: {got}").unwrap();
            let want = want.get(key.as_str()).copied().unwrap_or("none");
            if got != want {
                writeln!(wrong, "{key}: hash {got}, want {want}").unwrap();
            }
        }
    }
    if update {
        fs::write(GOLDEN, recorded).unwrap();
    } else {
        assert!(wrong.is_empty(), "\n{wrong}");
    }
}

// fold mirrors fold_period in the plugin: the beat it should settle on for a
// true beat period in seconds. The bands can't tell a beat from half or
// double of it, so the plugin takes the one between 0.35 and 0.71 s (85-170
// BPM), or between 0.55 and 1.1 s (55-110 BPM) for calm music.
fn fold(mut period: f64, calm: bool) -> f64 {
    let least = if calm { 0.55 } else { SQRT_2 / 4.0 };
    while period >= 2.0 * least {
        period /= 2.0;
    }
    while period < least {
        period *= 2.0;
    }
    period
}

// With a steady kick the camera covers one block per two beats.
#[test]
fn follows_tempo() {
    for bpm in [96.0, 120.0, 128.0, 150.0, 174.0] {
        let mut h = load(json!({}));
        let (mut mean, mut n) = (0.0, 0.0);
        for i in 0..400 {
            h.tick(music(bpm, i as f64 * TICK, 1.0), 7, 76, TICK);
            if i >= 200 {
                mean += h.flight().speed;
                n += 1.0;
            }
        }
        let state = h.flight();
        let (got, want) = (mean / n, 0.5 / fold(60.0 / bpm, false));
        assert!(
            state.confidence == 1.0 && (got - want).abs() <= 0.03 * want,
            "{bpm} BPM: speed {got:.4} blocks/s, confidence {:.2}, beat {:.3} s; \
             want speed {want:.4} and confidence 1",
            state.confidence,
            state.beat
        );
    }
}

// The camera stays in the streets, also while turning, and never jumps.
#[test]
fn stays_in_the_streets() {
    let mut h = load(json!({}));
    let mut last = (0.0, 0.0, 0.0);
    let mut turned = 0.0;
    for i in 0..6000 {
        h.tick(music(128.0, i as f64 * TICK, 1.0), 3, 20, TICK);
        let (x, _, z, yaw, _, _) = h.camera();
        let off_x = (x - BLOCK * (x / BLOCK).round()).abs();
        let off_z = (z - BLOCK * (z / BLOCK).round()).abs();
        assert!(
            off_x >= HALF + 0.4 || off_z >= HALF + 0.4,
            "tick {i}: camera at {x:.2}, {z:.2} is {off_x:.2} and {off_z:.2} \
             from the center of a tower"
        );
        if i > 0 {
            let (last_x, last_z, last_yaw) = last;
            let d = f64::hypot(x - last_x, z - last_z);
            assert!(d <= 0.6, "tick {i}: camera jumped {d:.2}");
            let turn = libm::remainder(yaw - last_yaw, 2.0 * PI).abs();
            assert!(
                turn <= 0.25,
                "tick {i}: camera turned {turn:.2} rad in one tick"
            );
            turned += turn;
        }
        last = (x, z, yaw);
    }
    assert!(
        turned >= PI,
        "camera only turned {turned:.2} rad in five minutes"
    );
}

// Recording is a track from tests/data/bands: the bands cliamp produced for
// each tick, and the times of its drum hits in seconds.
#[derive(Default)]
struct Recording {
    bpm: f64,
    kicks: Vec<f64>,
    snares: Vec<f64>,
    hats: Vec<f64>,
    bands: Vec<[f64; BANDS]>,
}

fn read_bands(path: &Path) -> Recording {
    let mut r = Recording::default();
    for line in fs::read_to_string(path).unwrap().lines() {
        let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
        let times = || -> Vec<f64> {
            let fields = rest.split_whitespace();
            fields.map(|field| field.parse().unwrap()).collect()
        };
        match key {
            _ if line.starts_with('#') => {}
            "bpm" => r.bpm = times()[0],
            "kicks" => r.kicks = times(),
            "snares" => r.snares = times(),
            "hats" => r.hats = times(),
            _ => {
                let mut bands = [0.0; BANDS];
                for (i, band) in bands.iter_mut().enumerate() {
                    let v = u16::from_str_radix(&line[3 * i..3 * i + 3], 16).unwrap();
                    *band = f64::from(v) / 4095.0;
                }
                r.bands.push(bands);
            }
        }
    }
    r
}

fn track(name: &str) -> Recording {
    read_bands(&Path::new("tests/data/bands").join(format!("{name}.txt")))
}

const WARM: f64 = 4.0; // seconds the plugin needs to learn the levels of a track

// listen plays a recording to the plugin. It returns the times at which the
// plugin found kicks, snares and hi-hats, and its flight after every tick.
fn listen(r: &Recording) -> ([Vec<f64>; 3], Vec<Flight>) {
    let mut h = load(json!({}));
    let mut found = [Vec::new(), Vec::new(), Vec::new()];
    let mut flights = Vec::new();
    let mut last = h.hits();
    for &bands in &r.bands {
        h.tick(bands, 3, 20, TICK);
        let now = h.hits();
        for i in 0..3 {
            // The hat counter goes down again when a hat turns out to be the
            // start of a snare.
            if now[i] != last[i] && (i != 2 || now[i] > last[i]) && h.host.clock >= WARM {
                found[i].push(h.host.clock);
            }
        }
        last = now;
        flights.push(h.flight());
    }
    (found, flights)
}

// matched counts the hits of a track from WARM on, and how many of them the
// plugin found. A hit counts as found if the plugin reacts within 160 ms.
fn matched(truth: &[f64], found: &[f64]) -> (usize, usize) {
    let (mut caught, mut total) = (0, 0);
    let mut used = vec![false; found.len()];
    for &at in truth {
        if at < WARM {
            continue;
        }
        total += 1;
        for (k, f) in found.iter().enumerate() {
            if !used[k] && (at - 0.03..=at + 0.16).contains(f) {
                used[k] = true;
                caught += 1;
                break;
            }
        }
    }
    (caught, total)
}

// Median beat and mean confidence.
fn tempo(flights: &[Flight]) -> (f64, f64) {
    let mut beats: Vec<f64> = flights.iter().map(|state| state.beat).collect();
    beats.sort_by(f64::total_cmp);
    let n = flights.len() as f64;
    let mean = flights.iter().map(|state| state.confidence / n).sum();
    (beats[beats.len() / 2], mean)
}

// tests/data/bands holds what the spectrum analysis of cliamp makes of
// synthetic drum tracks (recorded by probe). The plugin has to find the
// drums and the tempo in them.
//
// 10 bands at 20 Hz can't separate everything: the body of a snare looks
// like a kick, so a lone snare also counts as kicks, and a track without a
// snare gets the odd snare from whatever else moves in the mids. Those cases
// have a share of 0, which checks nothing.
#[test]
fn hears_the_drums() {
    // The share of kicks, snares and hats that must be found; -1 = none may
    // be found. calm: nothing in the top bands, so the slow tempo range
    // applies.
    for (name, kicks, snares, hats, calm) in [
        ("house", 0.95, 0.9, 0.0, false),
        ("techno", 0.95, 0.0, 0.0, false),
        ("rock", 0.95, 0.9, 0.0, false),
        ("dnb", 0.9, 0.85, 0.0, false),
        ("trap", 0.9, 0.9, 0.0, false),
        ("kick", 0.95, -1.0, -1.0, true),
        ("snare", 0.0, 0.95, -1.0, false),
        ("hats", -1.0, -1.0, 0.95, false),
        ("nodrums", -1.0, -1.0, -1.0, true),
        ("lofi", 0.75, 0.5, 0.0, true), // soft drums
    ] {
        let r = track(name);
        let (found, flights) = listen(&r);
        for ((drum, truth, share), found) in [
            ("kicks", &r.kicks, kicks),
            ("snares", &r.snares, snares),
            ("hi-hats", &r.hats, hats),
        ]
        .into_iter()
        .zip(&found)
        {
            let (caught, total) = matched(truth, found);
            let all = found.len();
            println!("{name}: {drum}: found {caught} of {total}, {all} detections in total");
            assert!(
                share >= 0.0 || all == 0,
                "{name}: {all} {drum} detected, the track has none"
            );
            assert!(
                share <= 0.0 || caught as f64 >= share * total as f64,
                "{name}: found {caught} of {total} {drum}, want {:.0}%",
                100.0 * share
            );
        }
        // The tempo needs a while to settle, so skip the first quarter.
        let (beat, confidence) = tempo(&flights[flights.len().div_ceil(4)..]);
        let want = fold(60.0 / r.bpm, calm);
        println!("{name}: beat {beat:.3} s, want {want:.3} s; confidence {confidence:.2}");
        assert!(
            (beat - want).abs() <= 0.04 * want && confidence >= 0.75,
            "{name}: beat {beat:.3} s, confidence {confidence:.2}; \
             want {want:.3} s and at least 0.75"
        );
    }
}

// The beat pulse is high around the kicks and low in between, also where a
// kick wasn't detected. The pulse option scales how much of it is drawn.
#[test]
fn pulse_of_the_beat() {
    for name in ["house", "rock", "lofi"] {
        let r = track(name);
        let mut h = load(json!({}));
        let mut pulse = Vec::new();
        for &bands in &r.bands {
            h.tick(bands, 3, 20, TICK);
            pulse.push(h.gibson.s.thump);
        }
        // Every beat of the track from its first kick on, kick or not.
        let beat = 60.0 / r.bpm;
        let (mut on, mut off, mut beats) = (0.0, 0.0, 0.0);
        let mut at = r.kicks[0];
        while at < pulse.len() as f64 * TICK - beat {
            // Before that the tempo hasn't locked yet.
            if at >= 8.0 {
                // The peak within 150 ms of the beat, and the value half a
                // beat later.
                let near = (at / TICK) as usize..=((at + 0.15) / TICK) as usize;
                on += pulse[near].iter().copied().fold(0.0, f64::max);
                off += pulse[((at + beat / 2.0 + 0.1) / TICK) as usize];
                beats += 1.0;
            }
            at += beat;
        }
        let (on, off) = (on / beats, off / beats);
        println!("{name}: pulse {on:.2} on the beat, {off:.2} between two beats");
        assert!(
            on >= 0.5 && off <= 0.5 * on,
            "{name}: pulse {on:.2} on the beat and {off:.2} between two beats"
        );
    }

    // pulse = 0 has to make a visible difference.
    let r = track("house");
    let (mut loud, mut mute) = (load(json!({})), load(json!({"pulse": "0"})));
    let mut differs = 0;
    for &bands in &r.bands {
        if loud.tick(bands, 26, 100, TICK) != mute.tick(bands, 26, 100, TICK) {
            differs += 1;
        }
    }
    assert!(
        differs >= r.bands.len() / 3,
        "pulse = 0 only changes {differs} of {} frames",
        r.bands.len()
    );
}

// The tempo is trusted for a few seconds after the music has stopped. The
// city must not go on pulsing to it.
#[test]
fn no_pulse_in_silence() {
    let mut h = load(json!({}));
    for i in 0..400 {
        h.tick(music(128.0, i as f64 * TICK, 1.0), 7, 76, TICK);
    }
    for i in 0..200 {
        h.tick([0.0; BANDS], 7, 76, TICK);
        let pulse = h.gibson.s.thump;
        assert!(
            i < 20 || pulse <= 0.05,
            "a pulse of {pulse:.2}, {:.2} s into the silence",
            (i + 1) as f64 * TICK
        );
    }
}

// Lo-fi at 75 BPM should take a block per two beats, not per two eighths,
// and not get faster over the minutes.
#[test]
fn calm_music_flies_slowly() {
    const TICKS: f64 = 60.0 / TICK; // a minute
    let r = track("lofi");
    let mut h = load(json!({}));
    let mut minute = [0.0; 5];
    for i in 0..(5.0 * TICKS) as usize {
        // The recording is 30 s long, so loop it.
        h.tick(r.bands[i % r.bands.len()], 3, 20, TICK);
        minute[(i as f64 / TICKS) as usize] += h.flight().speed / TICKS;
    }
    println!("blocks/s, minute by minute: {minute:.2?}");
    let want = r.bpm / 60.0 / 2.0;
    for (i, speed) in minute.iter().enumerate().skip(1) {
        assert!(
            (speed - want).abs() <= 0.08 * want,
            "minute {}: {speed:.2} blocks/s, want {want:.2}",
            i + 1
        );
    }
    assert!(
        minute[4] <= 1.05 * minute[1],
        "the flight speeds up: {:.2} blocks/s in minute 5, {:.2} in minute 2",
        minute[4],
        minute[1]
    );

    // The speed option scales it.
    let mut slow = load(json!({"speed": "0.5"}));
    let mut mean = 0.0;
    for i in 0..(2.0 * TICKS) as usize {
        slow.tick(r.bands[i % r.bands.len()], 3, 20, TICK);
        if i >= TICKS as usize {
            mean += slow.flight().speed / TICKS;
        }
    }
    assert!(
        (mean - minute[1] / 2.0).abs() <= 0.05 * minute[1],
        "speed = 0.5 gives {mean:.2} blocks/s, want half of {:.2}",
        minute[1]
    );
}

// When cliamp doesn't render for a moment, the music plays on. The beats
// have to be on time right after such a stall.
#[test]
fn keeps_the_beat_through_a_stall() {
    let mut h = load(json!({}));
    let beat = 60.0 / 128.0;
    let mut sec = 0.0;
    while sec < 20.0 {
        h.tick(music(128.0, sec, 1.0), 7, 76, TICK);
        sec += TICK;
    }
    sec += 0.7;
    h.host.clock += 0.7;
    let mut beats = 0;
    let mut last = h.gibson.s.predicted_at;
    let end = sec + 4.0;
    while sec < end {
        h.tick(music(128.0, sec, 1.0), 7, 76, TICK);
        let now = h.gibson.s.predicted_at;
        if now != last {
            last = now;
            beats += 1;
            let off = sec % beat;
            assert!(
                off <= 0.1 || off >= beat - 0.1,
                "a beat {:.2} s after the stall is {:.2} s off",
                sec - 20.7,
                off.min(beat - off)
            );
        }
        sec += TICK;
    }
    assert!(beats >= 6, "{beats} beats in the 4 s after the stall");
}

// Music after a silence of a few seconds or after a stop is another track,
// and its tempo is read like that of the first one. Otherwise lo-fi after
// techno flies at double tempo until the slow averages have come down.
#[test]
fn new_track() {
    let (techno, lofi) = (track("techno"), track("lofi"));
    for (secs, status) in [(4.0, Playing), (1.0, Stopped)] {
        let mut h = load(json!({}));
        for i in 0..600 {
            h.tick(techno.bands[i % techno.bands.len()], 3, 20, TICK);
        }
        h.gibson.status = status;
        for _ in 0..(secs / TICK) as usize {
            h.tick([0.0; BANDS], 3, 20, TICK);
        }
        h.gibson.status = Playing;
        for i in 0..200 {
            h.tick(lofi.bands[i % lofi.bands.len()], 3, 20, TICK);
        }
        let want = fold(60.0 / lofi.bpm, true);
        let now = h.flight();
        assert!(
            (now.beat - want).abs() <= 0.04 * want && now.confidence >= 0.5,
            "ten seconds into the lo-fi after {secs} s {}: beat {:.2} s, confidence {:.2}; \
             want {want:.2} s",
            if status == Stopped {
                "stopped"
            } else {
                "of silence"
            },
            now.beat,
            now.confidence
        );
    }
}

// After a turn the camera flies straight for a while, however fast the track
// is.
#[test]
fn turns_rarely() {
    for bpm in [128.0, 174.0] {
        let mut h = load(json!({}));
        let (mut dir, mut last, mut turns) = (0, f64::NEG_INFINITY, 0);
        let mut least = f64::INFINITY;
        for i in 0..6000 {
            h.tick(music(bpm, i as f64 * TICK, 1.0), 3, 20, TICK);
            let now = h.flight().dir;
            if now != dir {
                least = least.min(h.host.clock - last);
                (dir, last, turns) = (now, h.host.clock, turns + 1);
            }
        }
        println!("{bpm} BPM: {turns} turns in five minutes, at least {least:.2} s apart");
        assert!(
            least >= TURN_GAP - 0.5,
            "{bpm} BPM: two turns {least:.2} s apart, want at least {TURN_GAP:.1} s"
        );
        assert!(
            (30..=90).contains(&turns),
            "{bpm} BPM: {turns} turns in five minutes, want 30 to 90"
        );
    }
}

// init resets everything: afterwards the plugin behaves like a fresh one.
#[test]
fn restart() {
    let (mut used, mut fresh) = (load(json!({})), load(json!({})));
    for i in 0..300 {
        used.tick(music(150.0, i as f64 * TICK, 1.0), 7, 76, TICK);
    }
    used.restart();
    for i in 0..240 {
        let bands = music(128.0, i as f64 * TICK, 1.0);
        used.tick(bands, 7, 76, TICK);
        fresh.tick(bands, 7, 76, TICK);
        let (a, b) = (used.flight(), fresh.flight());
        assert!(
            a == b,
            "tick {i} after init: {a:?}, a fresh plugin has {b:?}"
        );
        let (a, b) = (used.camera(), fresh.camera());
        assert!(
            a == b,
            "tick {i} after init: camera {a:?}, a fresh plugin has {b:?}"
        );
    }
}

#[test]
fn pause_and_stop() {
    fn play(h: &mut Harness, secs: f64) {
        let mut i = 0.0;
        while i * TICK < secs {
            h.tick(music(128.0, h.host.clock, 1.0), 7, 76, TICK);
            i += 1.0;
        }
    }
    let silence = [0.0; BANDS];
    let mut h = load(json!({}));
    play(&mut h, 4.0);
    assert!(h.flight().speed != 0.0, "the camera is not moving");

    // A pause eases the camera to a stop. cliamp holds the frame number.
    h.gibson.status = Paused;
    let before = h.flight().speed;
    h.tick(silence, 7, 76, TICK);
    let speed = h.flight().speed;
    assert!(
        speed != 0.0 && speed < before,
        "speed {speed:.3} one tick into the pause, from {before:.3}"
    );
    // A redraw can come in the same millisecond. That is no break, so the
    // camera keeps its speed.
    h.draw(silence, 7, 76);
    let again = h.flight().speed;
    assert!(
        again == speed,
        "speed {again:.3} after a redraw at the same time, from {speed:.3}"
    );
    for _ in 0..80 {
        h.tick(silence, 7, 76, TICK);
    }
    let rest = h.flight();
    let still = h.tick(silence, 7, 76, TICK);
    for _ in 0..5 {
        assert!(
            h.tick(silence, 7, 76, TICK) == still,
            "the frame changes at rest"
        );
    }
    let now = h.flight();
    assert!(
        rest.speed == 0.0 && now.travel == rest.travel,
        "speed {:.3}, moved {:.4} blocks at rest",
        rest.speed,
        now.travel - rest.travel
    );

    // A stop halts it right away.
    h.gibson.status = Playing;
    play(&mut h, 3.0);
    h.gibson.status = Stopped;
    h.tick(silence, 7, 76, TICK);
    let speed = h.flight().speed;
    assert!(speed == 0.0, "speed {speed:.3} after a stop");
}

// glass returns the first sequence of a frame that sets a background color,
// or "".
fn glass(out: &str) -> &str {
    let mut rest = out;
    while let Some(at) = rest.find("\x1b[") {
        let Some(len) = rest[at..].find('m') else {
            break;
        };
        let code = &rest[at + 2..at + len];
        let flat = matches!(code.parse(), Ok(40..=47 | 100..=107));
        let tint = code.strip_prefix("48;2;").or(code.strip_prefix("48;5;"));
        if flat || tint.is_some_and(|color| !color.is_empty()) {
            return &rest[at..=at + len];
        }
        rest = &rest[at + len..];
    }
    ""
}

#[test]
fn config() {
    const FLOOR: &str = "\x1b[22;38;2;64;62;116m"; // hackers, the default
    const MECHANOONNA: &str = "\x1b[22;38;2;129;62;54m";
    const TINT: &str = "\x1b[48;2;";
    // The config, the escape sequence of the ground and the prefix of the
    // glass background sequence, "" for none.
    for (name, config, floor, tint) in [
        ("defaults", json!({}), FLOOR, TINT),
        (
            "index",
            json!({"floor": "8", "tower": "14", "beat": "200", "hot": "1", "glass": "236"}),
            "\x1b[22;2;90m",
            "\x1b[48;5;236m",
        ),
        (
            "hex",
            json!({"floor": "#102030"}),
            "\x1b[22;38;2;10;20;35m",
            TINT,
        ),
        (
            "black ground",
            json!({"floor": "#102030", "back": "#000000"}),
            "\x1b[22;38;2;10;19;29m",
            TINT,
        ),
        // A theme without a glass color.
        (
            "palette towers",
            json!({"theme": "mechanoonna", "tower": "6"}),
            MECHANOONNA,
            "",
        ),
        ("dotted glass", json!({"glass": "dots"}), FLOOR, ""),
        ("flat glass", json!({"glass": "8"}), FLOOR, "\x1b[100m"),
        (
            "glass color",
            json!({"tower": "6", "glass": "#58C6A2"}),
            FLOOR,
            TINT,
        ),
        (
            "comment after the value",
            json!({"floor": "244  # gray", "pulse": "1 # normal"}),
            "\x1b[22;2;38;5;244m",
            TINT,
        ),
        (
            "junk",
            json!({
                "floor": "abc", "tower": "#12", "beat": "-5", "hot": "", "back": "7",
                "pulse": "x", "glass": "on",
            }),
            FLOOR,
            TINT,
        ),
        (
            "too big",
            json!({"floor": "70000", "pulse": "99999999999", "glass": "70000"}),
            "\x1b[22;2;38;5;255m",
            "\x1b[48;5;255m",
        ),
        (
            "escape codes",
            json!({"floor": "7\x1b]0;x\x07", "tower": "#ffffff\x1b[2J"}),
            "\x1b[22;2;37m",
            TINT,
        ),
        ("no glass", json!({"glass": "off"}), FLOOR, ""),
    ] {
        let out = frame(config);
        assert!(out.contains(floor), "{name}: frame has no {floor:?}");
        let got = glass(&out);
        assert!(
            got.starts_with(tint) && tint.is_empty() == got.is_empty(),
            "{name}: glass {got:?} in the frame, want {tint:?}"
        );
        check_frame(&out, 7, 76);
    }
    // The # of a hex color may be left out.
    assert!(
        frame(json!({"floor": "102030"})) == frame(json!({"floor": "#102030"})),
        r#"floor = "102030" is not the color #102030"#
    );
}

// THEMES mirrors THEMES in the plugin, in the order the theme key cycles
// through: name, tower, floor, beat, hot and back, then glass and drop where
// a theme has its own. terminal is missing because it has no RGB colors.
const THEMES: [&str; 6] = [
    "hackers #81e3e8 #6a66b7 #a054e2 #e6fdff #00020f #50c3bc #b75049",
    "mechanoonna #e7c07c #c5564a #d94e38 #fff8e8 #1c1b19",
    "tokyo-night #7dcfff #bb9af7 #f7768e #e0af68 #1a1b26",
    "catppuccin #cba6f7 #89b4fa #f38ba8 #f9e2af #1e1e2e",
    "gruvbox #8ec07c #83a598 #fe8019 #fabd2f #282828",
    "kode #58c6a2 #9375ee #ee75d2 #deee75 #000000",
];

// The fields of a line of THEMES, "" for a missing one.
fn theme(line: &str) -> [&str; 8] {
    let mut fields = line.split(' ');
    array::from_fn(|_| fields.next().unwrap_or(""))
}

fn rgb(hex: &str) -> [u8; 3] {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

// frame returns the frame after three seconds of music with a config.
fn frame(config: Value) -> String {
    let mut h = load(config);
    let mut out = String::new();
    for i in 0..60 {
        out = h.tick(music(128.0, i as f64 * TICK, 1.0), 7, 76, TICK);
    }
    out
}

// A theme looks exactly like its colors set one by one, and is found under
// every spelling of its name.
#[test]
fn themes() {
    for line in THEMES {
        let [name, tower, floor, beat, hot, back, glass, drop] = theme(line);
        // Without a glass or drop color of its own, a theme uses tower and
        // beat. Set them anyway, or the default theme's would apply.
        let (glass, drop) = if glass.is_empty() {
            (tower, beat)
        } else {
            (glass, drop)
        };
        let want = frame(json!({
            "tower": tower, "floor": floor, "beat": beat, "hot": hot, "back": back,
            "glass": glass, "drop": drop,
        }));
        assert!(
            frame(json!({"theme": name})) == want,
            "theme {name:?} does not match its colors"
        );
        // The ground is drawn at 60% of the way from the background to floor.
        let (floor, back) = (rgb(floor), rgb(back));
        let mix = |i: usize| {
            let (a, b) = (f64::from(floor[i]), f64::from(back[i]));
            (b + (a - b) * 0.6 + 0.5).floor()
        };
        let code = format!("\x1b[22;38;2;{};{};{}m", mix(0), mix(1), mix(2));
        assert!(
            want.contains(&code),
            "{name}: frame has no ground color {code:?}"
        );
        check_frame(&want, 7, 76);
    }

    let tokyo = frame(json!({"theme": "tokyo-night"}));
    for name in [
        "Tokyo Night",
        "tokyonight",
        "TOKYO_NIGHT",
        " tokyo night  # the blue one",
        "tokyo-night-storm",
    ] {
        assert!(
            frame(json!({"theme": name})) == tokyo,
            "theme {name:?} should be tokyo-night"
        );
    }
    let plain = frame(json!({}));
    assert!(
        frame(json!({"theme": "hackers"})) == plain,
        "the default theme should be hackers"
    );
    for name in ["no such theme", "", "#58c6a2", "tokyo", "7\x1b[2J"] {
        assert!(
            frame(json!({"theme": name})) == plain,
            "theme {name:?} should fall back to the default"
        );
    }
    assert!(tokyo != plain, "tokyo-night looks like the default theme");

    // A color in the config overrides the one of the theme.
    let mixed = frame(json!({"theme": "tokyo-night", "floor": "#102030"}));
    assert!(
        mixed != tokyo && mixed.contains("\x1b[22;38;2;20;30;44m"),
        "floor in the config does not override the theme"
    );

    // terminal uses palette colors and dotted glass.
    let term = frame(json!({"theme": "terminal"}));
    assert!(
        term.contains("\x1b[22;2;34m") && glass(&term).is_empty(),
        "the terminal theme does not use palette colors"
    );

    // An unknown name is logged, an empty one is not.
    let warned = load(json!({"theme": "No Such Theme"})).host.warned;
    assert!(
        warned.len() == 1 && warned[0].contains("nosuchtheme"),
        "warnings for an unknown theme: {warned:?}"
    );
    let warned = load(json!({})).host.warned;
    assert!(warned.is_empty(), "warnings without a config: {warned:?}");
}

// The theme key cycles through the themes, and the pick survives a restart.
// Between the key and the config, whichever changed last wins.
#[test]
fn theme_key() {
    // after returns the frame after three seconds of music and some presses.
    fn after(h: &mut Harness, presses: usize) -> String {
        warm_up(h);
        for _ in 0..presses {
            h.press("ctrl+t");
        }
        next_frame(h)
    }
    let names = [
        "hackers",
        "mechanoonna",
        "tokyo-night",
        "catppuccin",
        "gruvbox",
        "kode",
        "terminal",
    ];
    let titles = [
        "Hackers",
        "Mechanoonna",
        "Tokyo Night",
        "Catppuccin",
        "Gruvbox",
        "Kode",
        "Terminal",
    ];
    for presses in 0..names.len() + 2 {
        let want = names[presses % names.len()];
        let mut h = load(json!({}));
        assert!(
            after(&mut h, presses) == after(&mut load(json!({"theme": want})), 0),
            "{presses} presses should give the theme {want}"
        );
        if presses > 0 {
            let said = h.host.said.last().unwrap();
            let title = titles[presses % names.len()];
            assert!(
                *said == format!("Hack the Gibson: {title}"),
                "status message after {presses} presses: {said:?}"
            );
        }
    }
    let h = load(json!({}));
    let about = h.host.keys.get("ctrl+t").map(String::as_str);
    assert!(about == Some("Next theme"), "key description: {about:?}");

    // The new theme shows right away, also while stopped.
    let mut h = load(json!({}));
    h.gibson.status = Stopped;
    let before = h.tick([0.0; BANDS], 7, 76, TICK);
    h.press("ctrl+t");
    assert!(
        h.tick([0.0; BANDS], 7, 76, TICK) != before,
        "a press does not show while stopped"
    );

    // Other visualizers bind the same key. While the Gibson isn't on screen,
    // a press leaves its theme alone.
    let mut h = load(json!({}));
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.host.clock += 5.0;
    h.press("ctrl+t");
    assert!(
        h.host.said.is_empty(),
        "a press switched the theme while the Gibson was not on screen: {:?}",
        h.host.said
    );
    // Right after switching to another visualizer, too.
    let mut h = load(json!({}));
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.leave();
    h.press("ctrl+t");
    assert!(
        h.host.said.is_empty(),
        "a press right after leaving the Gibson switched its theme: {:?}",
        h.host.said
    );
    // Back on screen, the key works again.
    h.restart();
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.press("ctrl+t");
    assert!(
        h.host.said.len() == 1,
        "after coming back, a press gave {:?}",
        h.host.said
    );

    // The pick survives a restart. Every start gets the store the run before
    // it left behind.
    let mut h = load(json!({}));
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.press("ctrl+t");
    h.press("ctrl+t");
    let two_on = after(&mut load(json!({"theme": names[2]})), 0);
    let mut h = start(json!({}), h.host.store, &[]);
    assert!(
        after(&mut h, 0) == two_on,
        "the picked theme is gone after a restart"
    );
    // A config change after that wins, and a press after that wins again.
    let gruvbox = || json!({"theme": "gruvbox"});
    let mut h = start(gruvbox(), h.host.store, &[]);
    assert!(
        after(&mut h, 0) == after(&mut load(gruvbox()), 0),
        "the picked theme hides a later config change"
    );
    let mut h = start(gruvbox(), h.host.store, &[]);
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.press("ctrl+t");
    let kode = after(&mut load(json!({"theme": "kode"})), 0); // the one after gruvbox
    let mut h = start(gruvbox(), h.host.store, &[]);
    assert!(
        after(&mut h, 0) == kode,
        "a pick made after a config change is gone after a restart"
    );
    // A pick that lost against the config stays gone, also when the config
    // goes back to the theme it had when the pick was made.
    let mut h = load(gruvbox());
    h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK);
    h.press("ctrl+t");
    let h = start(json!({"theme": "catppuccin"}), h.host.store, &[]);
    let mut h = start(gruvbox(), h.host.store, &[]);
    assert!(
        after(&mut h, 0) == after(&mut load(gruvbox()), 0),
        "an old pick came back when the config was set back"
    );
    // Junk in the store gives the default theme.
    for junk in [json!("no such theme"), json!(7), json!(true)] {
        let odd = HashMap::from([
            ("theme".to_string(), junk.clone()),
            ("config".to_string(), json!("")),
        ]);
        assert!(
            after(&mut start(json!({}), odd, &[]), 0) == after(&mut load(json!({})), 0),
            "{junk} in the store should give the default theme"
        );
    }

    // theme_key sets another key, or none. A key reserved by cliamp stays
    // unbound.
    let cases: [(&str, &[&str], &[&str]); 7] = [
        ("ctrl+n", &["ctrl+n"], &[]),
        (" Ctrl+N  # next", &["ctrl+n"], &[]),
        ("ctrl+]", &["ctrl+]"], &[]),
        ("alt+. # next", &["alt+."], &[]),
        ("off", &[], &[]),
        ("", &[], &[]),
        ("ctrl+t", &[], &["ctrl+t"]),
    ];
    for (key, want, taken) in cases {
        let mut h = start(json!({"theme_key": key}), HashMap::new(), taken);
        let bound: Vec<&String> = h.host.keys.keys().collect();
        assert!(
            bound == want,
            "theme_key {key:?} binds {bound:?}, want {want:?}"
        );
        check_frame(&h.tick(music(128.0, 0.0, 1.0), 7, 76, TICK), 7, 76);
    }
}

// `cliamp plugins call hack-the-gibson theme [name]` sets a theme or lists
// them.
#[test]
fn theme_command() {
    let (mut h, mut want) = (load(json!({})), load(json!({"theme": "tokyo-night"})));
    warm_up(&mut h);
    warm_up(&mut want);
    // The shell hands over the words of the name one by one.
    let out = h.call("theme", &["Tokyo", "Night"]);
    assert!(out == "Tokyo Night", "the command returned {out:?}");
    assert!(
        next_frame(&mut h) == next_frame(&mut want),
        "the command did not set the theme"
    );
    let list = h.call("theme", &[]);
    assert!(
        list.contains("* Tokyo Night") && list.contains("  Hackers"),
        "the command listed\n{list}"
    );
    assert!(
        h.call("theme", &["no such theme"]) == list,
        "an unknown name should list the themes"
    );
}

// warm_up plays three seconds of music.
fn warm_up(h: &mut Harness) {
    for i in 0..60 {
        h.tick(music(128.0, i as f64 * TICK, 1.0), 7, 76, TICK);
    }
}

// next_frame returns the frame of the tick after warm_up.
fn next_frame(h: &mut Harness) -> String {
    h.tick(music(128.0, 3.0, 1.0), 7, 76, TICK)
}

// With THEMES=dir this writes the theme screenshots of the README.
#[test]
#[ignore]
fn gallery() {
    let Some(dir) = env::var_os("THEMES").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&dir).unwrap();
    let (rows, cols) = (26, 100);
    for line in THEMES {
        let [name, .., back, _, _] = theme(line);
        let mut h = load(json!({"theme": name}));
        let mut out = String::new();
        for (i, s) in scenes()["music"].iter().enumerate() {
            if i as f64 * TICK > 4.2 {
                break;
            }
            out = h.tick(s.bands, rows, cols, TICK);
        }
        let file = dir.join(format!("{name}.png"));
        save(&file, &picture(&out, rows, cols, rgb(back)), cols * 2 * PX);
    }
}

// Dotted glass puts dots into cells that are blank otherwise. Colored glass
// must not add any.
#[test]
fn glass_of_dots() {
    fn cells(config: Value) -> usize {
        let mut h = load(config);
        let mut out = String::new();
        for i in 0..60 {
            out = h.tick(music(128.0, i as f64 * TICK, 1.0), 40, 140, TICK);
        }
        dots(&out)
    }
    let bare = cells(json!({"glass": "off"}));
    let shaded = cells(json!({}));
    assert!(
        shaded == bare,
        "{shaded} cells with dots with colored glass, {bare} without glass"
    );
    let dotted = cells(json!({"glass": "dots"}));
    assert!(
        dotted >= bare + 100,
        "{dotted} cells with dots with dotted glass, {bare} without glass"
    );
}

// dots counts the cells of a frame that are not blank.
fn dots(out: &str) -> usize {
    plain(out).chars().filter(|&cell| cell > '\u{2800}').count()
}

// cliamp v2.4.0 can tick every 16 ms. The plugin should still draw at most
// once per 40 ms and find the same kicks.
#[test]
fn fast_ticks() {
    fn run(dt: f64) -> (usize, usize) {
        let mut h = load(json!({}));
        let (mut kicks, mut draws) = (0, 0);
        let (mut last, mut last_kick) = (String::new(), 0.0);
        let mut i = 0.0;
        while i * dt < 20.0 {
            let out = h.tick(music(128.0, i * dt, 1.0), 7, 76, dt);
            if out != last {
                draws += 1;
            }
            last = out;
            let at = h.flight().last_kick;
            if at != last_kick && at > 0.0 {
                kicks += 1;
            }
            last_kick = at;
            i += 1.0;
        }
        (kicks, draws)
    }
    let (kicks, _) = run(TICK);
    let (fast, draws) = run(0.016);
    assert!(
        draws <= 500 + 2,
        "{draws} draws in 20 s, want at most one per 40 ms"
    );
    assert!(
        fast.abs_diff(kicks) <= 2,
        "{fast} kicks at 16 ms ticks, {kicks} at 50 ms"
    );
}

// Five minutes of music: no NaN or Inf anywhere, and the tempo stays locked.
#[test]
fn long_run() {
    let mut h = load(json!({}));
    for i in 0..6000 {
        let out = h.tick(music(128.0, i as f64 * TICK, 1.0), 3, 20, TICK);
        check_frame(&out, 3, 20);
    }
    let state = h.flight();
    for v in [state.beat, state.confidence, state.speed, state.travel] {
        assert!(v.is_finite(), "{state:?}");
    }
    assert!(
        state.confidence == 1.0 && state.travel >= 50.0,
        "after five minutes: {state:?}"
    );
}

// The clock of the tests stands still during a draw, so they all get the
// full picture. Draws that take 40 ms have to cost detail, or cliamp closes
// the plugin, and quick ones bring it back.
#[test]
fn slow_draws_cost_detail() {
    fn play(h: &mut Harness, lag: f64) -> usize {
        h.host.lag = lag;
        let mut out = String::new();
        for _ in 0..20 {
            out = h.tick(music(128.0, h.host.clock, 1.0), 40, 140, TICK);
            check_frame(&out, 40, 140);
            let lod = h.gibson.canvas.lod;
            assert!((1..=MAX_LOD).contains(&lod), "level of detail {lod}");
        }
        dots(&out)
    }
    let mut h = load(json!({}));
    let full = play(&mut h, 0.0);
    assert!(h.gibson.canvas.lod == 1, "a quick draw loses detail");
    let coarse = play(&mut h, 0.04);
    let lod = h.gibson.canvas.lod;
    assert!(
        lod == MAX_LOD && coarse < full,
        "level of detail {lod} after slow draws, {coarse} cells with dots from {full}"
    );
    let back = play(&mut h, 0.0);
    let lod = h.gibson.canvas.lod;
    assert!(
        lod == 1 && back > coarse,
        "level of detail {lod} after quick draws, {back} cells with dots from {coarse}"
    );
}

// cliamp gives render 50 ms. A full-screen frame should stay well below
// that. Run with cargo test --release full_screen -- --ignored --nocapture.
#[test]
#[ignore]
fn full_screen() {
    for (cols, rows) in [(140, 40), (300, 90)] {
        let mut h = load(json!({}));
        for i in 0..200 {
            h.tick(music(128.0, i as f64 * TICK, 1.0), rows, cols, TICK);
        }
        let start = Instant::now();
        for i in 200..400 {
            h.tick(music(128.0, i as f64 * TICK, 1.0), rows, cols, TICK);
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / 200.0;
        println!("{cols}x{rows}: {ms:.3} ms per frame");
    }
}

// PALETTE is the 16 terminal colors used for the PNGs: Mechanoonna.
const PALETTE: [&str; 16] = [
    "#1c1b19", "#c5564a", "#a89984", "#ebdbb2", "#908d88", "#afa499", "#d4bd99", "#fbf1c7",
    "#6b655c", "#d94e38", "#c2a571", "#f7df97", "#aaa090", "#cbae8e", "#e7c07c", "#fff8e8",
];

const PX: usize = 4; // pixels per Braille dot

// picture renders a frame like a terminal would, as rows of RGB pixels.
fn picture(out: &str, rows: usize, cols: usize, ground: [u8; 3]) -> Vec<u8> {
    const TEXT: [u8; 3] = [0xf0, 0xe4, 0xc5];
    let width = cols * 2 * PX;
    let mut img = vec![0; width * rows * 4 * PX * 3];
    let mut set = |x: usize, y: usize, c: [u8; 3]| {
        img[(y * width + x) * 3..][..3].copy_from_slice(&c);
    };
    let (mut fg, mut bg, mut faint) = (TEXT, ground, false);
    let (mut x, mut y) = (0, 0);
    let mut rest = out;
    while let Some(cell) = rest.chars().next() {
        if let Some(code) = rest.strip_prefix("\x1b[") {
            let (args, behind) = code.split_once('m').unwrap();
            rest = behind;
            let args: Vec<usize> = args
                .split(';')
                .map(|field| field.parse().unwrap_or(0))
                .collect();
            let mut i = 0;
            while i < args.len() {
                match args[i] {
                    0 => (fg, bg, faint) = (TEXT, ground, false),
                    1 | 22 => faint = false,
                    2 => faint = true,
                    49 => bg = ground,
                    n @ 30..=37 => fg = rgb(PALETTE[n - 30]),
                    n @ 90..=97 => fg = rgb(PALETTE[n - 82]),
                    n @ 40..=47 => bg = rgb(PALETTE[n - 40]),
                    n @ 100..=107 => bg = rgb(PALETTE[n - 92]),
                    n @ (38 | 48) if args[i + 1] == 2 => {
                        let c = [args[i + 2] as u8, args[i + 3] as u8, args[i + 4] as u8];
                        if n == 38 {
                            fg = c;
                        } else {
                            bg = c;
                        }
                        i += 4;
                    }
                    38 | 48 => i += 2, // 256-color index: not in the palette, ignored
                    _ => {}
                }
                i += 1;
            }
            continue;
        }
        rest = &rest[cell.len_utf8()..];
        if cell == '\n' {
            (x, y) = (0, y + 1);
            continue;
        }
        for i in 0..8 * PX * PX {
            set(x * 2 * PX + i % (2 * PX), y * 4 * PX + i / (2 * PX), bg);
        }
        let mut ink = fg;
        if faint {
            // Faint is drawn halfway to the background.
            ink = array::from_fn(|i| ((u16::from(fg[i]) + u16::from(bg[i])) / 2) as u8);
        }
        for (k, bit) in DOT.into_iter().enumerate() {
            if cell as u32 & u32::from(bit) != 0 {
                for i in 0..(PX - 1) * (PX - 1) {
                    let (px, py) = (i % (PX - 1), i / (PX - 1));
                    set((x * 2 + k % 2) * PX + px, (y * 4 + k / 2) * PX + py, ink);
                }
            }
        }
        x += 1;
    }
    img
}

// save writes the pixels of a picture as a PNG.
fn save(file: &Path, pixels: &[u8], width: usize) {
    let height = pixels.len() / 3 / width;
    let out = BufWriter::new(File::create(file).unwrap());
    let mut encoder = png::Encoder::new(out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(pixels).unwrap();
    writer.finish().unwrap();
}

// With SHOTS=dir this writes PNGs of a few frames, to check the picture
// without cliamp.
#[test]
#[ignore]
fn shots() {
    let Some(dir) = env::var_os("SHOTS").map(PathBuf::from) else {
        return;
    };
    fs::create_dir_all(&dir).unwrap();
    let [.., back, _, _] = theme(THEMES[0]);
    // The scene, the size of the panel and the seconds into the scene.
    let shots: [(&str, usize, usize, &[f64]); 4] = [
        ("music", 140, 40, &[2.0, 4.2, 6.0, 8.75, 11.1, 14.0]),
        // Kicks are 0.469 s apart here: one shot right after a kick, one
        // between two.
        ("music", 100, 26, &[12.2, 12.45]),
        ("music", 76, 7, &[4.2, 8.75, 11.1]),
        ("drop", 140, 40, &[6.4, 7.0, 8.0, 9.5]),
    ];
    for (scene, cols, rows, at) in shots {
        let mut h = load(json!({}));
        let mut next = 0;
        for (i, s) in scenes()[scene].iter().enumerate() {
            h.gibson.status = s.status;
            let out = h.tick(s.bands, rows, cols, TICK);
            if next < at.len() && i as f64 * TICK >= at[next] {
                let name = format!("{scene}-{cols}x{rows}-{:04.1}.png", at[next]);
                let pixels = picture(&out, rows, cols, rgb(back));
                save(&dir.join(&name), &pixels, cols * 2 * PX);
                let (x, y, z, yaw, pitch, roll) = h.camera();
                println!(
                    "{name}: camera {x:.1} {y:.1} {z:.1}, \
                     yaw {yaw:.2} pitch {pitch:.2} roll {roll:.2}, {:?}",
                    h.flight()
                );
                next += 1;
            }
        }
    }
}

// Prints what the plugin makes of every recording in the directory BANDS,
// tests/data/bands by default: its tempo against the one of the file, and
// for each drum the hits it caught, the hits of the file and the detections
// that match none. A recording of real music has no hit times, and its bpm
// may be half or double of what the plugin should find.
#[test]
#[ignore]
fn report() {
    let dir = env::var_os("BANDS").unwrap_or("tests/data/bands".into());
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    files.sort();
    for file in files {
        let r = read_bands(&file);
        let (found, flights) = listen(&r);
        let (beat, confidence) = tempo(&flights[flights.len() / 2..]);
        let name = file.file_stem().unwrap().to_string_lossy();
        let bpm = if beat > 0.0 { 60.0 / beat } else { 0.0 };
        print!(
            "{name:12} {:5.1} bpm, found {bpm:5.1}, confidence {confidence:.2}",
            r.bpm
        );
        for ((drum, truth), found) in [
            ("kicks", &r.kicks),
            ("snares", &r.snares),
            ("hats", &r.hats),
        ]
        .into_iter()
        .zip(&found)
        {
            let (caught, total) = matched(truth, found);
            print!(", {drum} {caught}/{total} +{}", found.len() - caught);
        }
        println!();
    }
}
