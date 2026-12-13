//! Hack the Gibson: a flight through a city of glass towers, like the Gibson
//! in Hackers (1995). Everything is drawn with Braille dots. The glass is a
//! background tint, or a dot pattern when the colors can't be shaded. Kick,
//! snare and hi-hat each trigger their own effect.
mod draw;
mod music;
mod state;
mod tempo;
mod theme;

use cliamp_plugin::{Frame, Reply, Value, plugin};

fn handle(_: &str, _: &Value) -> Reply {
    Ok(Value::Null)
}

// An empty panel for now.
fn draw(frame: &Frame) -> Vec<u8> {
    let line = "\u{2800}".repeat(frame.cols);
    vec![line; frame.rows].join("\n").into_bytes()
}

plugin!(handle, draw);
