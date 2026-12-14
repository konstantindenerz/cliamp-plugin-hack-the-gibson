// probe records what a plugin gets from cliamp for a track. It runs PCM through
// the spectrum analysis of cliamp, tick by tick like the player does, and
// writes the bands to text files that the plugin tests replay.
//
//	go run . dir             # synthetic tracks, with the true hits
//	go run . -pcm music dir  # real music: music/*.f32, mono, 44.1 kHz
//
// It needs a checkout of cliamp next to this repo, see go.mod.
package main

import (
	"encoding/binary"
	"flag"
	"fmt"
	"math"
	"math/cmplx"
	"math/rand"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/bjarneo/cliamp/ui"
)

const (
	sr   = 44100
	tick = 0.05 // seconds per cliamp tick
)

var pcmDir = flag.String("pcm", "", "record the *.f32 files of this directory instead of the synthetic tracks")

// host is the plugin side of cliamp's visualizer: it keeps the bands the
// visualizer hands over when it asks for a frame.
type host struct {
	bands [ui.DefaultSpectrumBands]float64
}

func (h *host) InitVis(string, int, int) {}
func (h *host) DestroyVis(string)        {}

func (h *host) RenderVis(_ string, bands [ui.DefaultSpectrumBands]float64, _, _ int, _ uint64) string {
	h.bands = bands
	return ""
}

// play runs pcm through the analysis of cliamp, tick by tick, and returns the
// bands of each tick as handed to a plugin.
func play(pcm []float64) [][ui.DefaultSpectrumBands]float64 {
	h := &host{}
	v := ui.NewVisualizer(sr)
	v.Rows, v.Cols = 3, 20
	v.RegisterPluginVisualizers([]string{"probe"}, h)
	mode, _ := v.ModeByName("probe")
	v.SetMode(mode)
	base := time.Unix(1_700_000_000, 0)
	var bands [][ui.DefaultSpectrumBands]float64
	for at := tick; at < float64(len(pcm))/sr; at += tick {
		end := int(at * sr)
		start := max(0, end-2048)
		now := base.Add(time.Duration(at * float64(time.Second)))
		v.Tick(ui.VisTickContext{Now: now, Playing: true, Analyze: func(spec ui.VisAnalysisSpec) []float64 {
			return v.Analyze(pcm[start:end], spec)
		}})
		v.Render()
		bands = append(bands, h.bands)
	}
	return bands
}

// track is a mix plus the times of its hits.
type track struct {
	name, file          string
	bpm                 float64
	pcm                 []float64
	kicks, snares, hats []float64
}

type hit struct {
	at   float64 // in beats
	gain float64
}

// build mixes a track of secs seconds from one-bar patterns (4 beats). sub
// turns the kick into an 808 that doubles as the bass, muffled low-passes the
// mix like lo-fi.
func build(file, name string, bpm, secs float64, kicks, snares, hats []hit, bass, pad float64, sub, muffled bool) track {
	rng := rand.New(rand.NewSource(1))
	n := int(secs * sr)
	pcm := make([]float64, n)
	beat := 60 / bpm
	t := track{name: name, file: file, bpm: bpm, pcm: pcm}
	add := func(at float64, length float64, f func(sec float64) float64) {
		start := int(at * sr)
		for i := 0; i < int(length*sr) && start+i < n; i++ {
			pcm[start+i] += f(float64(i) / sr)
		}
	}
	for bar := 0; bar < int(secs/(4*beat)); bar++ {
		origin := float64(bar) * 4 * beat
		for _, k := range kicks {
			at := origin + k.at*beat
			t.kicks = append(t.kicks, at)
			phase, tail := 0.0, 0.12
			if sub {
				tail = 0.45
			}
			add(at, tail*4, func(sec float64) float64 {
				// A sine that drops from 158 to 48 Hz, plus a click.
				phase += 2 * math.Pi * (48 + 110*math.Exp(-sec/0.03)) / sr
				click := 0.0
				if sec < 0.004 {
					click = 0.4 * (rng.Float64()*2 - 1)
				}
				return k.gain * (0.9*math.Sin(phase)*math.Exp(-sec/tail) + click)
			})
		}
		for _, s := range snares {
			at := origin + s.at*beat
			t.snares = append(t.snares, at)
			last := 0.0
			add(at, 0.35, func(sec float64) float64 {
				// A body at 190 Hz plus high-passed noise.
				white := rng.Float64()*2 - 1
				high := white - 0.85*last
				last = white
				return s.gain * (0.35*math.Sin(2*math.Pi*190*sec)*math.Exp(-sec/0.07) + 0.45*high*math.Exp(-sec/0.1))
			})
		}
		for _, hh := range hats {
			at := origin + hh.at*beat
			t.hats = append(t.hats, at)
			a, b := 0.0, 0.0
			add(at, 0.12, func(sec float64) float64 {
				// Noise differenced twice, which leaves only the top end.
				white := rng.Float64()*2 - 1
				d1 := white - a
				a = white
				d2 := d1 - b
				b = d1
				return hh.gain * 0.16 * d2 * math.Exp(-sec/0.025)
			})
		}
		root := []float64{55, 55, 65.4, 49}[bar%4]
		for q := 0; q < 8 && bass > 0; q++ {
			add(origin+float64(q)*beat/2+0.02, beat/2-0.03, func(sec float64) float64 {
				env := math.Min(1, sec/0.01) * math.Exp(-sec/0.25)
				return bass * env * (math.Sin(2*math.Pi*root*sec) + 0.4*math.Sin(2*math.Pi*2*root*sec) + 0.2*math.Sin(2*math.Pi*3*root*sec))
			})
		}
		if pad > 0 {
			add(origin, 4*beat, func(sec float64) float64 {
				sum := 0.0
				for _, f := range []float64{220, 277.2, 329.6, 440, 880, 1318} {
					sum += math.Sin(2 * math.Pi * f * sec)
				}
				return pad * sum * (0.8 + 0.2*math.Sin(2*math.Pi*0.3*sec))
			})
		}
	}
	if muffled {
		// Tape hiss, then two one-pole low-passes at 4 kHz.
		k := 1 - math.Exp(-2*math.Pi*4000/sr)
		a, b := 0.0, 0.0
		for i := range pcm {
			a += (pcm[i] + 0.02*(rng.Float64()*2-1) - a) * k
			b += (a - b) * k
			pcm[i] = b
		}
	}
	for i := range pcm {
		pcm[i] = math.Tanh(0.8 * pcm[i]) // stands in for a mastering limiter
	}
	return t
}

func tracks(secs float64) []track {
	four := []hit{{0, 1}, {1, 1}, {2, 1}, {3, 1}}
	backbeat := []hit{{1, 1}, {3, 1}}
	off8 := []hit{{0.5, 1}, {1.5, 1}, {2.5, 1}, {3.5, 1}}
	var all8, all16 []hit
	for i := range 8 {
		all8 = append(all8, hit{float64(i) / 2, 0.7 + 0.3*float64(i%2)})
	}
	for i := range 16 {
		all16 = append(all16, hit{float64(i) / 4, 0.5 + 0.5*float64((i+1)%2)})
	}
	return []track{
		build("house", "house: 4 kicks, clap 2+4, offbeat hats", 128, secs, four, backbeat, off8, 0.25, 0.03, false, false),
		build("techno", "techno: 4 kicks, 16th hats, no snare", 138, secs, four, nil, all16, 0.3, 0.02, false, false),
		build("rock", "rock: kick 1+3, snare 2+4, 8th hats", 100, secs, []hit{{0, 1}, {2, 1}, {2.5, 0.8}}, backbeat, all8, 0.25, 0.04, false, false),
		build("dnb", "dnb: break, 16th hats", 174, secs, []hit{{0, 1}, {2.5, 1}}, backbeat, all16, 0.3, 0.03, false, false),
		build("trap", "trap: 808 kicks, snare 3, hat rolls", 140, secs, []hit{{0, 1}, {1.5, 0.9}, {2.75, 0.9}}, []hit{{2, 1}}, all16, 0, 0.03, true, false),
		build("kick", "kick only", 120, secs, four, nil, nil, 0, 0, false, false),
		build("snare", "snare only", 120, secs, nil, backbeat, nil, 0, 0, false, false),
		build("hats", "hats only", 120, secs, nil, nil, all8, 0, 0, false, false),
		build("nodrums", "no drums: bass and pad", 120, secs, nil, nil, nil, 0.3, 0.05, false, false),
		build("lofi", "lofi: muffled, soft drums, swung hats", 75, secs,
			[]hit{{0, 0.8}, {2, 0.7}, {2.75, 0.4}}, []hit{{1, 0.6}, {3, 0.6}},
			[]hit{{0, 0.5}, {0.62, 0.4}, {1, 0.5}, {1.62, 0.4}, {2, 0.5}, {2.62, 0.4}, {3, 0.5}, {3.62, 0.4}},
			0.3, 0.06, false, true),
	}
}

func mean(xs []float64) float64 {
	sum := 0.0
	for _, x := range xs {
		sum += x
	}
	return sum / float64(len(xs))
}

// write records the bands of a track, so the plugin tests run without cliamp.
// A band is 3 hex digits, 000 to fff.
func write(t track, dir string) {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		panic(err)
	}
	var out strings.Builder
	fmt.Fprintf(&out, "# %s\n# The bands that cliamp gives a plugin, one line per tick of 50 ms.\n# Recorded by probe; do not edit.\n", t.name)
	fmt.Fprintf(&out, "bpm %g\n", t.bpm)
	for _, row := range []struct {
		name string
		at   []float64
	}{{"kicks", t.kicks}, {"snares", t.snares}, {"hats", t.hats}} {
		out.WriteString(row.name)
		for _, at := range row.at {
			fmt.Fprintf(&out, " %.3f", at)
		}
		out.WriteByte('\n')
	}
	for _, bands := range play(t.pcm) {
		for _, b := range bands {
			fmt.Fprintf(&out, "%03x", int(math.Round(math.Max(0, math.Min(1, b))*4095)))
		}
		out.WriteByte('\n')
	}
	if err := os.WriteFile(filepath.Join(dir, t.file+".txt"), []byte(out.String()), 0o644); err != nil {
		panic(err)
	}
}

// fft is an in-place radix-2 FFT. len(x) must be a power of two.
func fft(x []complex128) {
	n := len(x)
	for i, j := 1, 0; i < n; i++ {
		bit := n >> 1
		for ; j&bit != 0; bit >>= 1 {
			j ^= bit
		}
		j ^= bit
		if i < j {
			x[i], x[j] = x[j], x[i]
		}
	}
	for size := 2; size <= n; size <<= 1 {
		w := cmplx.Exp(complex(0, -2*math.Pi/float64(size)))
		for start := 0; start < n; start += size {
			f := complex(1, 0)
			for k := 0; k < size/2; k++ {
				a, b := x[start+k], x[start+k+size/2]*f
				x[start+k], x[start+k+size/2] = a+b, a-b
				f *= w
			}
		}
	}
}

// reference estimates the beat period of pcm in seconds, independently of
// the plugin: spectral flux every 10 ms, then the lag between 0.33 and 1 s
// whose multiples line up the onsets best.
func reference(pcm []float64) float64 {
	const size, hop = 1024, 441
	window := make([]float64, size)
	for i := range window {
		window[i] = 0.5 * (1 - math.Cos(2*math.Pi*float64(i)/float64(size-1)))
	}
	var flux []float64
	prev := make([]float64, size/2)
	buf := make([]complex128, size)
	for start := 0; start+size <= len(pcm); start += hop {
		for i := range buf {
			buf[i] = complex(pcm[start+i]*window[i], 0)
		}
		fft(buf)
		sum := 0.0
		for k := 1; k < size/2; k++ {
			level := math.Log(1 + 100*cmplx.Abs(buf[k]))
			sum += math.Max(0, level-prev[k])
			prev[k] = level
		}
		flux = append(flux, sum)
	}
	// Remove the slow part: the mean of the second around each frame.
	flat := make([]float64, len(flux))
	for i := range flux {
		lo, hi := max(0, i-50), min(len(flux), i+50)
		flat[i] = math.Max(0, flux[i]-mean(flux[lo:hi]))
	}
	ac := func(lag int) float64 {
		sum := 0.0
		for i := lag; i < len(flat); i++ {
			sum += flat[i] * flat[i-lag]
		}
		return sum / float64(len(flat)-lag)
	}
	best, bestLag := 0.0, 0
	for lag := 33; lag <= 100; lag++ {
		if score := ac(lag) + ac(2*lag) + ac(3*lag) + ac(4*lag); score > best {
			best, bestLag = score, lag
		}
	}
	a, b, c := ac(bestLag-1), ac(bestLag), ac(bestLag+1)
	shift := 0.0
	if d := a - 2*b + c; d < 0 {
		shift = 0.5 * (a - c) / d
	}
	return (float64(bestLag) + shift) * hop / sr
}

// music records the raw PCM files of a directory (f32le, mono, 44.1 kHz).
// There is no ground truth for the hits here, so a file has none, and its
// bpm is the one of the reference.
func music(src, dir string) {
	files, _ := filepath.Glob(filepath.Join(src, "*.f32"))
	if len(files) == 0 {
		fmt.Fprintln(os.Stderr, "no *.f32 files in", src)
		os.Exit(1)
	}
	sort.Strings(files)
	for _, file := range files {
		raw, err := os.ReadFile(file)
		if err != nil {
			panic(err)
		}
		pcm := make([]float64, len(raw)/4)
		for i := range pcm {
			pcm[i] = float64(math.Float32frombits(binary.LittleEndian.Uint32(raw[4*i:])))
		}
		name := filepath.Base(file)
		write(track{name: name, file: strings.TrimSuffix(name, ".f32"), bpm: 60 / reference(pcm), pcm: pcm}, dir)
	}
}

func main() {
	flag.Parse()
	if flag.NArg() != 1 {
		fmt.Fprintln(os.Stderr, "usage: probe [-pcm music] dir")
		os.Exit(2)
	}
	dir := flag.Arg(0)
	if *pcmDir != "" {
		music(*pcmDir, dir)
		return
	}
	for _, t := range tracks(30) {
		write(t, dir)
	}
}
