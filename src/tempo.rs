use crate::state::{FLUX_LEN, State, TICK};
use std::f64::consts::SQRT_2;

// The tempo is read as a beat of LAG_MIN to LAG_MAX ticks (60 to 185 BPM).
const LAG_MIN: usize = 13;
const LAG_MAX: usize = 40;
const PRIOR_WIDTH: f64 = 1.0; // octaves
// The bands can't tell a beat from half or double of it, so the period is
// folded into one octave: FOLD to 2 * FOLD seconds (85 to 170 BPM), or 55 to
// 110 BPM for calm music.
const FOLD: f64 = 0.5 / SQRT_2;
const FOLD_CALM: f64 = 0.55;
const FOLD_SLACK: f64 = 1.08; // the beat may be this far outside the octave before it's refolded
const SALIENT: f64 = 1.5; // best score against the mean score, to count as a beat
const SAME: f64 = 0.06; // periods this close are the same tempo
const MARGIN: f64 = 1.3; // another tempo has to score this much better
const RIVAL_WINS: u32 = 3; // this many checks in a row to take over
const CONF_STEP: f64 = 0.25;
const PHASES: usize = 16;
const ACF_MAX: usize = 4 * LAG_MAX + 3; // refining the period looks 3 ticks past 4 beats

// A beat also repeats at its multiples, so half and double tempo fit the
// music just as well. prior prefers the period closest to 0.5 s. i counts
// quarter ticks from LAG_MIN, like the index of scores below.
fn prior(i: usize) -> f64 {
    let octaves = libm::log((LAG_MIN as f64 + i as f64 / 4.0) * TICK / 0.5) / libm::log(2.0);
    let off = octaves / PRIOR_WIDTH;
    libm::exp(-0.5 * (off * off))
}

// Autocorrelation at a fractional lag.
fn acf_at(acf: &[f64], lag: f64) -> f64 {
    let whole = lag.floor() as usize;
    acf[whole] + (acf[whole + 1] - acf[whole]) * (lag - whole as f64)
}

// Where the top of a peak lies between its three samples, as an offset of
// -0.5..0.5 from the middle one.
fn peak_offset(before: f64, top: f64, after: f64) -> f64 {
    let bend = before - 2.0 * top + after;
    if bend < 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

// Music repeats every two beats more than every single one, and its eighths
// repeat too, so a period may be double the beat or half of it. fold_period
// moves it into the octave for the current mood.
pub fn fold_period(mut period: f64, calm: bool) -> f64 {
    let least = if calm { FOLD_CALM } else { FOLD };
    while period >= 2.0 * least {
        period /= 2.0;
    }
    while period < least {
        period *= 2.0;
    }
    period
}

impl State {
    // How well the current beat still fits: the best score near its period,
    // near half of it and near double.
    fn current_score(&self, scores: &[f64]) -> f64 {
        let mut best = 0.0;
        for factor in [0.5, 1.0, 2.0] {
            let ticks = self.beat * factor / TICK;
            let from = ((ticks * (1.0 - SAME) - LAG_MIN as f64) * 4.0).ceil() as i64;
            let to = ((ticks * (1.0 + SAME) - LAG_MIN as f64) * 4.0).floor() as i64;
            for i in i64::max(from, 0)..=i64::min(to, scores.len() as i64 - 1) {
                best = f64::max(best, scores[i as usize]);
            }
        }
        best
    }

    // Forgets the tempo and the mood, so the next track is read like the
    // first one. Otherwise lo-fi after techno flies at double tempo until
    // the slow averages have come down, which takes twenty seconds.
    pub fn forget_tempo(&mut self) {
        self.flux = [0.0; FLUX_LEN];
        self.beat = 0.0;
        self.confidence = 0.0;
        self.rival = 0.0;
        self.rival_count = 0;
        self.avg_all = 0.0; // update_calm starts over
    }

    // Reads the beat from the rises of all bands instead of the kicks alone:
    // a breakbeat has its kicks off the beat and the snare on it. The beat
    // is the lag at which the flux repeats, at its multiples too.
    pub fn estimate_tempo(&mut self) {
        // The flux oldest first with two zeros on either side, the same
        // smoothed and less its mean, its autocorrelation by lag in ticks,
        // the score per period, and the flux summed per part of a beat.
        let mut raw = [0.0; FLUX_LEN + 4];
        let mut wave = [0.0; FLUX_LEN];
        let mut acf = [0.0; ACF_MAX + 1];
        let mut scores = [0.0; (LAG_MAX - LAG_MIN) * 4 + 1];
        let mut phases = [0.0; PHASES];

        // cliamp analyzes the audio every other tick, so a rise shows up a
        // tick early or late. Without smoothing, beats that fall between two
        // ticks don't correlate.
        let mut mean = 0.0;
        for i in 0..FLUX_LEN {
            raw[i + 2] = self.flux[(self.flux_head + 1 + i) % FLUX_LEN];
            mean += raw[i + 2] / FLUX_LEN as f64;
        }
        let mut power = 0.0;
        for i in 0..FLUX_LEN {
            let v = (raw[i] + 2.0 * raw[i + 1] + 3.0 * raw[i + 2] + 2.0 * raw[i + 3] + raw[i + 4])
                / 9.0;
            let v = f64::max(0.0, v - mean);
            wave[i] = v;
            power += v * v;
        }
        let (mut best, mut lag) = (0.0, 0.0);
        let mut total = 0.0;
        if power > 1e-6 {
            for l in LAG_MIN..=ACF_MAX {
                let mut sum = 0.0;
                for t in l..FLUX_LEN {
                    sum += wave[t] * wave[t - l];
                }
                acf[l] = sum / (FLUX_LEN - l) as f64;
            }
            for (i, kept) in scores.iter_mut().enumerate() {
                let l = LAG_MIN as f64 + i as f64 / 4.0;
                let score = (acf_at(&acf, l)
                    + acf_at(&acf, 2.0 * l)
                    + acf_at(&acf, 3.0 * l)
                    + acf_at(&acf, 4.0 * l))
                    * prior(i);
                *kept = score;
                total += score;
                if score > best {
                    (best, lag) = (score, l);
                }
            }
        }
        if best <= 0.0 || best * (scores.len() as f64) < SALIENT * total {
            // No beat in there.
            self.confidence = f64::max(0.0, self.confidence - CONF_STEP / 2.0);
            return;
        }

        // Refine the period at four beats, where it's four times as precise.
        let mut at = (4.0 * lag + 0.5).floor() as usize;
        for l in at - 2..=at + 2 {
            if acf[l] > acf[at] {
                at = l;
            }
        }
        let peak = acf[at];
        let mut period = fold_period(
            (at as f64 + peak_offset(acf[at - 1], peak, acf[at + 1])) / 4.0 * TICK,
            self.calm,
        );
        // A period right at the edge of the octave lands on the other side
        // at the next check, and the flight would double its speed. So stay
        // with the current beat, unless that one has left the octave for
        // good.
        let least = if self.calm { FOLD_CALM } else { FOLD };
        let octave = least / FOLD_SLACK..2.0 * least * FOLD_SLACK;
        if self.beat > 0.0 && !octave.contains(&self.beat) {
            self.beat = fold_period(self.beat, self.calm);
        }
        if (2.0 * period - self.beat).abs() < SAME * self.beat {
            period *= 2.0;
        } else if (period / 2.0 - self.beat).abs() < SAME * self.beat {
            period /= 2.0;
        }

        if self.beat == 0.0 || (period - self.beat).abs() < SAME * self.beat {
            self.beat = if self.beat == 0.0 {
                period
            } else {
                self.beat + (period - self.beat) * 0.4
            };
            self.confidence = f64::min(1.0, self.confidence + CONF_STEP);
            self.rival_count = 0;
        } else if best > MARGIN * self.current_score(&scores) {
            // Another tempo fits much better. It takes over if it lasts.
            self.confidence = f64::max(0.0, self.confidence - CONF_STEP / 2.0);
            if (period - self.rival).abs() < SAME * self.rival {
                self.rival_count += 1;
            } else {
                self.rival = period;
                self.rival_count = 1;
            }
            if self.rival_count >= RIVAL_WINS {
                self.beat = period;
                self.rival_count = 0;
            }
        } else {
            // The current beat fits about as well. Dense music has many
            // periods that do; don't hop between them.
            self.confidence = f64::min(1.0, self.confidence + CONF_STEP);
            self.rival_count = 0;
        }

        // Phase: the part of the beat that collects the most flux is the beat.
        let ticks = self.beat / TICK;
        for (t, v) in wave.iter().enumerate() {
            let part = ((FLUX_LEN - 1 - t) as f64 % ticks / ticks * PHASES as f64).floor() as usize;
            phases[part % PHASES] += v;
        }
        let (mut most, mut part) = (0.0, 0);
        for (i, &sum) in phases.iter().enumerate() {
            if sum > most {
                (most, part) = (sum, i);
            }
        }
        let shift = peak_offset(
            phases[(part + PHASES - 1) % PHASES],
            most,
            phases[(part + 1) % PHASES],
        );
        let ago = (part as f64 + 0.5 + shift) / PHASES as f64 * ticks;
        self.beat_at = self.clock - ago * TICK;
    }
}
