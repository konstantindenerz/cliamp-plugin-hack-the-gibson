use std::f64::consts::PI;

pub const BANDS: usize = 10;

// Simulation step in seconds. Independent of how often cliamp calls render.
pub const TICK: f64 = 0.025;

pub const SILENCE_STOP: f64 = 0.5; // s of silence before the camera stops
pub const FLUX_LEN: usize = 240; // ticks of onset history the tempo is read from (6 s)

// City layout: one tower per block, streets in between.
pub const BLOCK: f64 = 2.9;
pub const HALF: f64 = 0.5; // half the width of a tower
pub const TALL: f64 = 2.5;
const TURN: f64 = BLOCK / 2.0; // turn radius at a crossing

// Directions 0..3: north, east, south, west.
pub const DX: [f64; 4] = [0.0, 1.0, 0.0, -1.0];
pub const DZ: [f64; 4] = [1.0, 0.0, -1.0, 0.0];

pub const PULSES: usize = 6; // ground pulses alive at once

pub const NEVER: f64 = f64::NEG_INFINITY;

// The camera.
const EYE: f64 = 0.9; // height above the ground
const BOB: f64 = 0.35; // extra height at full loudness
const CLIMB: f64 = 6.0; // extra height in a drop
const TILT: f64 = 0.04; // looks down a little
const DIVE: f64 = 0.42; // and more from above the roofs
const BANK: f64 = 0.16;

// Kick, snare, hi-hat. A hit is a rise over bands from..=to that tops
// mean + k * deviation of the recent rises, and floor. gap is the least
// distance between two hits in ticks: 240 kicks a minute.
pub struct Onset {
    pub from: usize,
    pub to: usize,
    pub k: f64,
    pub floor: f64,
    pub gap: u32,
    pub mean: f64,
    pub dev: f64,
    pub since: u32,
    pub over: f64,
}

impl Onset {
    fn new(from: usize, to: usize, k: f64, floor: f64, gap: u32) -> Onset {
        Onset {
            from,
            to,
            k,
            floor,
            gap,
            mean: 0.03,
            dev: 0.02,
            since: gap,
            over: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Pulse {
    pub x: f64,
    pub z: f64,
    pub dx: f64,
    pub dz: f64,
    pub at: f64,
    pub strength: f64, // 0 = unused
}

// The record every module reads, so all of its fields are pub.
pub struct State {
    pub pace: f64, // the speed option, a factor on the flight speed

    pub travel: f64, // blocks flown
    pub speed: f64,  // blocks/s
    pub loud: f64,   // overall level, smoothed, 0..1
    pub clock: f64,  // s of playback; stands still while paused
    pub playing: bool,
    pub mute: f64, // s left in which hits are ignored
    pub has_prev: bool,
    pub last_kick: f64,

    // Tempo. flux is a ring of the onset strength per tick, the newest at
    // flux_head. beat is the period in s (0 = none yet), beat_at the time of
    // a beat. rival is a period that may take over, rival_count how many
    // checks in a row it has won.
    pub flux: [f64; FLUX_LEN],
    pub flux_head: usize,
    pub since_tempo: u32, // ticks
    pub beat: f64,
    pub beat_at: f64,
    pub confidence: f64, // 0..1
    pub rival: f64,
    pub rival_count: u32,

    // Slow averages of the top three bands and of all of them. Music with
    // hardly any highs, like lo-fi, counts as calm.
    pub avg_top: f64,
    pub avg_all: f64,
    pub calm: bool,

    // Drops: a short energy average against a long one.
    pub energy_fast: f64,
    pub energy_slow: f64,
    pub drop_at: f64,
    pub drop: f64,  // envelope, 0..1
    pub lift: f64,  // 0 in the streets, 1 above the roofs
    pub heard: f64, // s of sound since the last silence
    pub quiet: f64, // s of silence

    // Snares roll the camera, alternating sides.
    pub roll: f64,
    pub roll_to: f64,
    pub roll_side: f64,

    // Route. The current leg starts at crossing (nx, nz) and runs one block
    // in direction dir.
    pub leg: i64,
    pub nx: i64,
    pub nz: i64,
    pub prev_dir: usize,
    pub dir: usize,
    pub next_dir: usize,
    pub turned_at: f64,
    pub turned_leg: i64, // first leg after the last turn

    pub pulse_count: u64,
    pub scan_at: f64,
    pub scan_up: bool,

    // thump is the pulse of the beat and snap that of the snare: both jump
    // on a hit and decay right away. predicted_at is the last beat that came
    // from the tempo instead of a kick.
    pub thump: f64,
    pub snap: f64,
    pub predicted_at: f64,
    pub beat_phase: f64,

    pub hat_count: u64,
    pub hat_at: f64,
    pub hat_strength: f64,

    // Range of each band. Starts inverted, so the first frame sets it.
    pub band_min: [f64; BANDS],
    pub band_max: [f64; BANDS],
    pub level: [f64; BANDS], // each band within its range, smoothed
    pub prev: [f64; BANDS],
    pub typical: [f64; 3], // usual hit strength per drum
    pub pulses: [Pulse; PULSES],
    pub last_bands: [f64; BANDS], // the bands of the previous frame

    pub onsets: [Onset; 3],
}

// Stable pseudo-random number in [0, 1) for item i. slot selects the stream.
pub fn hash(i: f64, slot: f64) -> f64 {
    let x = libm::sin(i * 12.9898 + slot * 78.233) * 43758.5453;
    x - x.floor()
}

// Direction of a leg, given the one before: mostly straight on, 15% each for
// left and right.
pub fn pick_turn(leg: i64, dir: usize) -> usize {
    let r = hash(leg as f64, 1.0);
    if r < 0.15 {
        (dir + 1) % 4
    } else if r < 0.3 {
        (dir + 3) % 4
    } else {
        dir
    }
}

impl State {
    pub fn new(pace: f64) -> State {
        State {
            pace,
            travel: 0.0,
            speed: 0.0,
            loud: 0.0,
            clock: 0.0,
            playing: false,
            mute: 0.0,
            has_prev: false,
            last_kick: NEVER,
            flux: [0.0; FLUX_LEN],
            flux_head: FLUX_LEN - 1,
            since_tempo: 0,
            beat: 0.0,
            beat_at: 0.0,
            confidence: 0.0,
            rival: 0.0,
            rival_count: 0,
            avg_top: 0.0,
            avg_all: 0.0,
            calm: false,
            energy_fast: 0.0,
            energy_slow: 0.0,
            drop_at: NEVER,
            drop: 0.0,
            lift: 0.0,
            heard: 0.0,
            quiet: SILENCE_STOP,
            roll: 0.0,
            roll_to: 0.0,
            roll_side: 1.0,
            leg: 0,
            nx: 0,
            nz: 0,
            prev_dir: 0,
            dir: 0,
            next_dir: 0,
            turned_at: NEVER,
            turned_leg: 0,
            pulse_count: 0,
            scan_at: NEVER,
            scan_up: false,
            thump: 0.0,
            snap: 0.0,
            predicted_at: NEVER,
            beat_phase: 0.0,
            hat_count: 0,
            hat_at: NEVER,
            hat_strength: 0.0,
            band_min: [1.0; BANDS],
            band_max: [0.0; BANDS],
            level: [0.0; BANDS],
            prev: [0.0; BANDS],
            typical: [0.0; 3],
            pulses: [Pulse {
                x: 0.0,
                z: 0.0,
                dx: 0.0,
                dz: 0.0,
                at: NEVER,
                strength: 0.0,
            }; PULSES],
            last_bands: [0.0; BANDS],
            onsets: [
                Onset::new(0, 2, 2.0, 0.05, 10),
                Onset::new(3, 5, 2.0, 0.04, 8),
                Onset::new(6, 9, 1.8, 0.025, 6),
            ],
        }
    }

    pub fn reset(&mut self) {
        *self = State::new(self.pace);
    }

    // Camera position, then yaw, pitch and roll in radians. A turn is a
    // quarter circle around the corner of a crossing, from the middle of one
    // block to the middle of the next.
    pub fn camera(&self) -> (f64, f64, f64, f64, f64, f64) {
        let t = (self.travel - self.leg as f64) * BLOCK;
        let dir = self.dir;
        let (mut ax, mut az) = (DX[dir], DZ[dir]);
        let mut x = (self.nx as f64 + 0.5) * BLOCK;
        let mut z = (self.nz as f64 + 0.5) * BLOCK;
        let mut turn = None;
        if t < TURN && self.prev_dir != dir {
            // Second half of the turn into this leg.
            let angle = (1.0 + t / TURN) * PI / 4.0;
            turn = Some((ax, az, angle));
            (ax, az) = (DX[self.prev_dir], DZ[self.prev_dir]);
        } else if t > BLOCK - TURN && self.next_dir != dir {
            // First half of the turn out of it.
            x += ax * BLOCK;
            z += az * BLOCK;
            let angle = (t - BLOCK + TURN) / TURN * PI / 4.0;
            turn = Some((DX[self.next_dir], DZ[self.next_dir], angle));
        }
        let mut yaw = dir as f64 * PI / 2.0;
        let mut bank = 0.0;
        if let Some((bx, bz, angle)) = turn {
            let (sine, cosine) = (libm::sin(angle), libm::cos(angle));
            x += TURN * (ax * (sine - 1.0) + bx * (1.0 - cosine));
            z += TURN * (az * (sine - 1.0) + bz * (1.0 - cosine));
            yaw = libm::atan2(ax * cosine + bx * sine, az * cosine + bz * sine);
            bank = (ax * bz - az * bx) * BANK * libm::sin(2.0 * angle);
        } else {
            x += ax * t;
            z += az * t;
        }
        (
            x,
            EYE + BOB * self.loud + CLIMB * self.lift,
            z,
            yaw,
            TILT + DIVE * self.lift,
            bank + self.roll,
        )
    }
}
