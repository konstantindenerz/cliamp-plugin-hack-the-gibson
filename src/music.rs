use crate::state::{
    BANDS, BLOCK, DX, DZ, FLUX_LEN, NEVER, PULSES, SILENCE_STOP, State, TICK, hash, pick_turn,
};
use crate::tempo;

const BEATS_PER_BLOCK: f64 = 2.0;
const CRUISE: f64 = 0.5; // blocks/s without a tempo
const LOUD_GAIN: f64 = 0.4;
const DROP_BOOST: f64 = 0.6; // share of speed a drop adds

// Between two turns: at least this many seconds and blocks.
pub const TURN_GAP: f64 = 2.5;
const TURN_BLOCKS: i64 = 2;

// The tempo is read every TEMPO_EVERY ticks. Hi-hats count half in the flux,
// or the eighths pass for the beat.
const TEMPO_EVERY: u32 = 20;
const FLUX_WEIGHT: [f64; 3] = [1.0, 1.0, 0.5];
// The drums, in the order of the onsets.
const KICK: usize = 0;
const SNARE: usize = 1;
const HAT: usize = 2;
// Music turns calm when the top bands hold less than MUFFLED of the level,
// and lively again above BRIGHT.
const MUFFLED: f64 = 0.045;
const BRIGHT: f64 = 0.06;
const LOCK: f64 = 0.3; // speed change per beat of phase error
const LOCK_MAX: f64 = 0.15;

// A drop: the short energy average jumps above the long one.
const DROP_RATIO: f64 = 1.5;
const DROP_FLOOR: f64 = 0.12;
const DROP_GAP: f64 = 8.0; // s between drops
const DROP_WARMUP: f64 = 4.0; // s of music before a drop counts
const SILENCE: f64 = 0.02;
const NEW_TRACK: f64 = 3.0; // s of silence after which the music counts as another track
const MUTE: f64 = 0.3; // s without hits after a break, while the bands rise again
const DROP_RISE: f64 = 0.15;
const DROP_FADE: f64 = 0.6;
const DROP_LIFE: f64 = 2.5;
const HOVER: f64 = 2.2; // s above the roofs

// A predicted beat fires LEAD seconds early, because the bands lag the
// sound.
const LEAD: f64 = 0.05;
const BEAT_THUMP: f64 = 0.7; // its thump at full confidence

const HIT_TYPICAL: f64 = 0.6; // strength of a hit as strong as the recent ones
const ROLL: f64 = 0.035; // camera roll per snare
const HAT_WAIT: u32 = 2; // no hi-hat within this many ticks of a snare
const PULSE_FROM: f64 = 2.5 * BLOCK; // a pulse across the street starts this far to the side

const BAND_RELAX: f64 = 0.08; // how fast the range of a band closes in, per second
const BAND_SPAN: f64 = 0.12; // its least width

// Smoothing factor per tick for a rate of r per second.
fn per_tick(r: f64) -> f64 {
    1.0 - libm::exp(-r * TICK)
}

// The rates per second. They go through per_tick where they are used.
const K_SPEED: f64 = 2.0;
const K_FALL: f64 = 2.5;
const K_LOUD: f64 = 1.5;
const K_LEVEL_UP: f64 = 12.0;
const K_LEVEL_DOWN: f64 = 6.0;
const K_ROLL: f64 = 14.0;
const K_LIFT: f64 = 2.5;
const K_FAST: f64 = 4.0;
const K_SLOW: f64 = 0.15;
const K_THUMP: f64 = 8.0;
const K_SNAP: f64 = 11.0;

// cliamp smooths the bands and hands over their state at the end of a frame,
// with a faster attack than release. These are its two rates.
const EASE_UP: f64 = 34.0;
const EASE_DOWN: f64 = 10.0;

impl State {
    // Tracks each band against its own recent range. Returns the overall
    // loudness, 0..1.
    fn track_levels(&mut self, bands: &[f64; BANDS]) -> f64 {
        let (lo, hi, level) = (&mut self.band_min, &mut self.band_max, &mut self.level);
        let mut loud = 0.0;
        for i in 0..BANDS {
            let b = bands[i];
            hi[i] = f64::max(b, hi[i] - BAND_RELAX * TICK);
            lo[i] = f64::min(b, lo[i] + BAND_RELAX * TICK);
            let v = (b - lo[i]) / f64::max(hi[i] - lo[i], BAND_SPAN);
            let old = level[i];
            level[i] = old + (v - old) * per_tick(if v > old { K_LEVEL_UP } else { K_LEVEL_DOWN });
            loud += v / BANDS as f64;
        }
        loud
    }

    // Starts a pulse of light on the ground. They alternate between running
    // down a street next to the camera (or the one it is in) and crossing
    // the street ahead.
    fn spawn_pulse(&mut self, strength: f64) {
        let n = self.pulse_count;
        self.pulse_count = n + 1;
        let one = &mut self.pulses[(n % PULSES as u64) as usize];
        let (ax, az) = (DX[self.dir], DZ[self.dir]);
        let x = (self.nx as f64 + 0.5) * BLOCK;
        let z = (self.nz as f64 + 0.5) * BLOCK;
        if n.is_multiple_of(2) {
            let lane = ((hash(n as f64, 2.0) * 3.0).floor() - 1.0) * BLOCK;
            let back = (self.travel - self.leg as f64) * BLOCK - 1.0;
            one.x = x + az * lane + ax * back;
            one.z = z - ax * lane + az * back;
            one.dx = ax;
            one.dz = az;
        } else {
            let ahead = (1.0 + (hash(n as f64, 2.0) * 3.0).floor()) * BLOCK;
            let side = if hash(n as f64, 3.0) < 0.5 { -1.0 } else { 1.0 };
            one.x = x + ax * ahead - az * side * PULSE_FROM;
            one.z = z + az * ahead + ax * side * PULSE_FROM;
            one.dx = az * side;
            one.dz = -ax * side;
        }
        one.at = self.clock;
        one.strength = strength;
    }

    // Decides between calm and lively from the share of the top bands, and
    // refolds the beat when that changes.
    fn update_calm(&mut self, top: f64, all: f64) {
        if all < SILENCE {
            return;
        }
        if self.avg_all == 0.0 {
            self.avg_top = top;
            self.avg_all = all;
        }
        self.avg_top += (top - self.avg_top) * per_tick(K_SLOW);
        self.avg_all += (all - self.avg_all) * per_tick(K_SLOW);
        let share = self.avg_top / self.avg_all;
        let mut calm = self.calm;
        if share < MUFFLED {
            calm = true;
        } else if share > BRIGHT {
            calm = false;
        }
        if calm != self.calm {
            self.calm = calm;
            if self.beat > 0.0 {
                self.beat = tempo::fold_period(self.beat, calm);
            }
        }
    }

    fn thump(&mut self, strength: f64) {
        self.thump = f64::max(self.thump, strength);
    }

    // Thumps on the beats of the tempo, so the city also beats where no kick
    // was found.
    fn predict_beat(&mut self) {
        if self.beat <= 0.0 || self.confidence < 0.5 {
            return;
        }
        let beats = (self.clock + LEAD - self.beat_at) / self.beat;
        let phase = beats - beats.floor();
        // The phase wraps on a beat. It can also wrap when the tempo was
        // just re-read, so require most of a beat since the last one.
        // Not in silence: the tempo is trusted for seconds after the sound
        // has stopped, and the city would go on pulsing.
        let sound = self.quiet < SILENCE_STOP;
        if sound && phase < self.beat_phase && self.clock - self.predicted_at > 0.6 * self.beat {
            self.predicted_at = self.clock;
            self.thump(BEAT_THUMP * self.confidence);
        }
        self.beat_phase = phase;
    }

    // Finds kick, snare and hi-hat as rises, not levels, so a loud bass line
    // doesn't hide the kicks.
    fn detect_hits(&mut self, bands: &[f64; BANDS]) {
        let mut flux = 0.0;
        if self.has_prev {
            let prev = &self.prev;
            for (part, o) in self.onsets.iter_mut().enumerate() {
                let mut rise = 0.0;
                for i in o.from..=o.to {
                    rise += f64::max(0.0, bands[i] - prev[i]);
                }
                flux += rise * FLUX_WEIGHT[part];
                let threshold = f64::max(o.mean + o.k * o.dev, o.floor);
                o.over = rise / threshold;
                o.mean = o.mean * 0.92 + rise * 0.08;
                o.dev = o.dev * 0.92 + (rise - o.mean).abs() * 0.08;
            }
            for part in 0..self.onsets.len() {
                let o = &self.onsets[part];
                let over = o.over;
                let mut hit = over > 1.0 && o.since + 1 >= o.gap;
                if part == HAT {
                    // A snare is noise from the mids up, so highs that rise
                    // right after one are not a hi-hat.
                    hit &= self.onsets[SNARE].since > HAT_WAIT;
                }
                self.onsets[part].since = if hit { 0 } else { o.since + 1 };
                if hit && self.mute <= 0.0 {
                    // Rate the hit against the recent ones, or every kick
                    // looks hard.
                    let usual = self.typical[part];
                    let mut strength = HIT_TYPICAL;
                    if usual > 0.0 {
                        strength = f64::min(1.0, HIT_TYPICAL * over / usual);
                        self.typical[part] = usual + (over - usual) * 0.2;
                    } else {
                        self.typical[part] = over;
                    }
                    match part {
                        KICK => {
                            self.spawn_pulse(strength);
                            self.thump(strength);
                            self.last_kick = self.clock;
                        }
                        SNARE => {
                            // A frame of light runs up the towers, the next
                            // one down.
                            self.roll_to = self.roll_side * ROLL;
                            self.roll_side = -self.roll_side;
                            self.scan_at = self.clock;
                            self.scan_up = !self.scan_up;
                            self.snap = f64::max(self.snap, strength);
                            // Sometimes the highs of a snare rise a tick
                            // before its mids. Take that hi-hat back.
                            if self.clock - self.hat_at < (HAT_WAIT as f64 + 0.5) * TICK {
                                self.hat_count -= 1;
                                self.hat_at = NEVER;
                            }
                        }
                        _ => {
                            self.hat_count += 1;
                            self.hat_at = self.clock;
                            self.hat_strength = strength;
                        }
                    }
                }
            }
        }
        self.has_prev = true;
        self.prev = *bands;
        self.flux_head = (self.flux_head + 1) % FLUX_LEN;
        self.flux[self.flux_head] = flux;
    }

    // Finds drops in the raw energy. A drop lifts the camera above the
    // roofs.
    fn detect_drop(&mut self, energy: f64) {
        if energy < SILENCE {
            self.heard = 0.0;
            self.quiet += TICK;
        } else {
            if self.quiet >= NEW_TRACK {
                self.forget_tempo();
            }
            self.quiet = 0.0;
            if self.heard == 0.0 {
                // A track that starts out of silence is no drop.
                self.energy_fast = energy;
                self.energy_slow = energy;
            }
            self.heard += TICK;
        }
        self.energy_fast += (energy - self.energy_fast) * per_tick(K_FAST);
        // During warm-up the long average follows as fast as the short one.
        let k = if self.heard < DROP_WARMUP {
            K_FAST
        } else {
            K_SLOW
        };
        self.energy_slow += (energy - self.energy_slow) * per_tick(k);
        let jump =
            self.energy_fast > DROP_RATIO * self.energy_slow && self.energy_fast > DROP_FLOOR;
        if jump && self.heard >= DROP_WARMUP && self.clock - self.drop_at > DROP_GAP {
            self.drop_at = self.clock;
        }
        let age = self.clock - self.drop_at;
        self.drop = if !(0.0..=DROP_LIFE).contains(&age) {
            0.0
        } else if age < DROP_RISE {
            age / DROP_RISE
        } else {
            libm::exp(-(age - DROP_RISE) / DROP_FADE)
        };
        let above = if (0.0..HOVER).contains(&age) {
            1.0
        } else {
            0.0
        };
        self.lift += (above - self.lift) * per_tick(K_LIFT);
        if self.lift < 1e-4 {
            self.lift = 0.0;
        }
    }

    // One block per BEATS_PER_BLOCK beats when the tempo is known, else the
    // cruise speed. Zero in silence.
    fn target_speed(&self) -> f64 {
        if self.quiet >= SILENCE_STOP {
            return 0.0;
        }
        let mut target = CRUISE + LOUD_GAIN * self.loud;
        if self.beat > 0.0 {
            // Phase error in beats. It is 0 when the camera is at a crossing
            // or in the middle of a block on the beat. With a speed other
            // than 1 there is no such place, so there is nothing to lock to.
            let mut err = BEATS_PER_BLOCK * self.travel - (self.clock - self.beat_at) / self.beat;
            err -= err.round();
            let lock = if self.pace == 1.0 {
                (-LOCK * err).clamp(-LOCK_MAX, LOCK_MAX) * (1.0 - self.drop)
            } else {
                0.0
            };
            target += ((1.0 + lock) / (BEATS_PER_BLOCK * self.beat) - target) * self.confidence;
        }
        target * (1.0 + DROP_BOOST * self.drop) * self.pace
    }

    // Moves the camera by one tick and, at each crossing, picks the
    // direction of the leg after the next.
    fn fly(&mut self) {
        self.travel += self.speed * TICK;
        while self.travel - self.leg as f64 >= 1.0 {
            self.leg += 1;
            self.nx += DX[self.dir] as i64;
            self.nz += DZ[self.dir] as i64;
            let mut next_dir = self.next_dir;
            if self.clock - self.turned_at >= TURN_GAP
                && self.leg + 1 - self.turned_leg >= TURN_BLOCKS
            {
                next_dir = pick_turn(self.leg + 1, next_dir);
                if next_dir != self.next_dir {
                    self.turned_at = self.clock;
                    self.turned_leg = self.leg + 1;
                }
            }
            self.prev_dir = self.dir;
            self.dir = self.next_dir;
            self.next_dir = next_dir;
        }
    }

    // The bands at share `after` of the way through a frame of span seconds.
    fn between(&self, bands: &[f64; BANDS], after: f64, span: f64) -> [f64; BANDS] {
        let up = (1.0 - libm::exp(-EASE_UP * after * span)) / (1.0 - libm::exp(-EASE_UP * span));
        let down =
            (1.0 - libm::exp(-EASE_DOWN * after * span)) / (1.0 - libm::exp(-EASE_DOWN * span));
        let from = &self.last_bands;
        let mut mid = [0.0; BANDS];
        for i in 0..BANDS {
            let change = bands[i] - from[i];
            mid[i] = from[i] + change * if change > 0.0 { up } else { down };
        }
        mid
    }

    // One tick of playback.
    fn step(&mut self, bands: &[f64; BANDS]) {
        self.loud += (self.track_levels(bands) - self.loud) * per_tick(K_LOUD);
        self.clock += TICK;
        if !self.playing {
            // The bands rise out of the break. That is no drum hit.
            self.has_prev = false;
            self.mute = MUTE;
            self.playing = true;
        }
        self.mute = f64::max(0.0, self.mute - TICK);
        self.thump -= self.thump * per_tick(K_THUMP);
        self.snap -= self.snap * per_tick(K_SNAP);
        self.detect_hits(bands);
        self.predict_beat();
        self.roll += (self.roll_to - self.roll) * per_tick(K_ROLL);
        self.since_tempo += 1;
        if self.since_tempo >= TEMPO_EVERY {
            self.since_tempo = 0;
            self.estimate_tempo();
        }
        let mut sum = 0.0;
        for b in bands {
            sum += b;
        }
        self.detect_drop(sum / BANDS as f64);
        self.update_calm(
            (bands[BANDS - 3] + bands[BANDS - 2] + bands[BANDS - 1]) / 3.0,
            sum / BANDS as f64,
        );

        self.speed += (self.target_speed() - self.speed) * per_tick(K_SPEED);
        self.fly();
    }

    // The last tick of a frame gets the bands as cliamp gave them, the ticks
    // before it get the bands on the way there. missed is the playback no
    // frame was rendered for, in seconds.
    pub fn play(&mut self, bands: &[f64; BANDS], steps: usize, missed: f64) {
        // The music played on through the gap. The clock and the onset
        // history skip it too, or the beats are counted from where they were
        // and the city pulses between them for a few seconds.
        let skipped = (missed / TICK + 0.5).floor();
        self.clock += skipped * TICK;
        for _ in 0..f64::min(skipped, FLUX_LEN as f64) as usize {
            self.flux_head = (self.flux_head + 1) % FLUX_LEN;
            self.flux[self.flux_head] = 0.0;
        }
        if !self.playing {
            // Nothing to ease from after a break.
            self.last_bands = *bands;
        }
        for i in 1..steps {
            let mid = self.between(bands, i as f64 / steps as f64, steps as f64 * TICK);
            self.step(&mid);
        }
        self.step(bands);
        self.last_bands = *bands;
    }

    // The camera eases to a stop.
    pub fn rest(&mut self) {
        self.playing = false;
        self.thump -= self.thump * per_tick(K_THUMP);
        self.snap -= self.snap * per_tick(K_SNAP);
        self.speed -= self.speed * per_tick(K_FALL);
        if self.speed < 0.01 {
            self.speed = 0.0;
        }
        self.fly();
    }
}
