//! Hack the Gibson: a flight through a city of glass towers, like the Gibson
//! in Hackers (1995). Everything is drawn with Braille dots. The glass is a
//! background tint, or a dot pattern when the colors can't be shaded. Kick,
//! snare and hi-hat each trigger their own effect.
mod draw;
mod gibson;
mod music;
mod state;
mod tempo;
#[cfg(test)]
mod tests;
mod theme;

use cliamp_plugin::{Frame, Reply, Value, call, json, plugin};
use gibson::{FRAME, Gibson, Host, Status};
use state::BANDS;
use std::cell::{Cell, RefCell};
use theme::Config;

thread_local! {
    static ACTIVE: RefCell<Option<Gibson>> = const { RefCell::new(None) };
    static LAST_FRAME: Cell<u64> = const { Cell::new(0) };
}

struct Cliamp;

// A failed host call is not worth stopping the picture for.
impl Host for Cliamp {
    fn now(&mut self) -> f64 {
        // The diagnostic host has no clock. Count the frames there.
        match call("time", json!({})).ok().and_then(|t| t.as_f64()) {
            Some(ms) => ms / 1000.0,
            None => LAST_FRAME.get() as f64 * FRAME,
        }
    }

    fn recall(&mut self, key: &str) -> Value {
        call("store.get", json!({"key": key})).unwrap_or(Value::Null)
    }

    fn remember(&mut self, key: &str, value: &str) {
        let _ = call("store.set", json!({"key": key, "value": value}));
    }

    fn forget(&mut self) {
        let _ = call("store.clear", json!({}));
    }

    fn bind(&mut self, key: &str, about: &str) -> Result<(), String> {
        call("keymap.bind", json!({"key": key, "description": about})).map(|_| ())
    }

    fn say(&mut self, text: &str) {
        let _ = call("ui.message", json!({"text": text}));
    }

    fn warn(&mut self, text: &str) {
        let _ = call("log", json!({"level": "warn", "message": text}));
    }
}

fn read_status(player: &Value) -> Option<Status> {
    match player["status"].as_str()? {
        "playing" => Some(Status::Playing),
        "paused" => Some(Status::Paused),
        "stopped" => Some(Status::Stopped),
        _ => None,
    }
}

// After a frame that took too long cliamp closes the instance and starts a
// new one with the next event, without vis.init. So whichever event comes
// first reads the config and the store.
fn start() -> Gibson {
    let config = call("config", json!({})).unwrap_or(Value::Null);
    let mut gibson = Gibson::new(&mut Cliamp, Config::from(config));
    let player = call("player.get", json!({})).ok();
    if let Some(status) = player.as_ref().and_then(read_status) {
        gibson.status = status;
    }
    gibson
}

fn handle(method: &str, params: &Value) -> Reply {
    ACTIVE.with_borrow_mut(|active| {
        let gibson = active.get_or_insert_with(start);
        match method {
            "vis.init" => gibson.init(),
            "vis.destroy" => gibson.leave(),
            "playback.state" => {
                if let Some(status) = read_status(params) {
                    gibson.status = status;
                }
            }
            // cliamp delivers no key but the one the plugin bound.
            "key" => gibson.next_theme(&mut Cliamp),
            "command.theme" => {
                let args: Vec<&str> = params
                    .as_array()
                    .map(|args| args.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                return Ok(json!(gibson.theme_command(&mut Cliamp, &args)));
            }
            // app.start has nothing to do but start the plugin, which binds
            // the key.
            _ => {}
        }
        Ok(Value::Null)
    })
}

fn draw(frame: &Frame) -> Vec<u8> {
    LAST_FRAME.set(frame.number);
    let mut bands = [0.0; BANDS];
    for (band, level) in bands.iter_mut().zip(&frame.bands) {
        // A band that is not a number would blank the picture until the
        // visualizer is selected again, so it counts as 0.
        if level.is_finite() {
            *band = *level as f64;
        }
    }
    ACTIVE.with_borrow_mut(|active| {
        active
            .get_or_insert_with(start)
            .render(&mut Cliamp, &bands, frame.number, frame.rows, frame.cols)
            .as_bytes()
            .to_vec()
    })
}

plugin!(handle, draw);

// Mess with the best, die like the rest.
//
//           ##########
//       ##################
//     ##    ################
//   ########    #############
//   ############    ###########
// ########  ########      #####
// ########  ########      #####
// ########################   ###
// ###########################
// ######  ##############  ######
//   ######  ##########  ######
//   ########          ########
//     ######################
//       ##################
//           ##########
//
//        HACK THE PLANET
