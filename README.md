# Régie

*English · [Français](README.fr.md)*

![Régie](docs/regie.en.png)

A tool for Linux, with a window and a command line, that **reads the stems of a song and proposes a mix**: a fader and a
pan for every track, high-pass filters, a few cuts that make room for the vocal, and fader moves
that hold the vocal against what plays behind it. It writes the result as a **DAWproject** file,
which Bitwig Studio opens as an ordinary project: every decision is a fader, an equaliser band or
an automation point that can be moved by hand.

It works offline, on the whole song at once. It does not judge whether a mix sounds good: it
brings the tracks to a balanced starting point by the measures of the published research on
mixing, and leaves the taste to the person who mixes.

## Project status

Régie is young, and the work of one person with one song at hand. What has been verified so far:

- By the automated tests (91): the loudness measure against the test signal of EBU Tech 3341 and
  the coefficients printed in ITU-R BS.1770, the filters, the reading of WAV files, the archive,
  the decisions on a synthetic song of nine tracks, the timing of vocals on synthetic syllables,
  and the sound through the five plugins with the state written for each.
- The project file validates against the XML schema of DAWproject 1.0 (`xmllint`).
- **In Bitwig Studio, on one real song** (a guitar and a vocal): the project opens, the plugins
  load with their state, the cut vocal plays with its fades, and a saved Bitwig project is
  mixed again beside the original, which is never written over.
- **Listened to there by its author**, and corrected from what was heard: the cutting and the
  tuning of the vocal, the timing of the guitar, the breaths, the plate reverb.
- **No large session went through it yet**: nothing with real drums, a bass and many tracks.
- The window was checked on screen captures in both languages.

## Use

```sh
regie ~/stems/my-song              # every .wav file of the folder is a track
regie ~/stems/my-song --bpm 96     # the tempo of the song, if the project is to follow its bars
```

Export one WAV file per track from the host, all starting at the same point and at the same
sample rate. Name the files after what they hold: the role of a track is read from its name.

In `~/stems/my-song/regie/` the tool writes:

| File | What it is |
|---|---|
| `my-song.dawproject` | The project. In Bitwig Studio: File › Open, or drop the file on the window. |
| `after.wav` | The proposed mix, to listen to right away. |
| `before.wav` | The stems added as they are, brought to the same loudness, to compare fairly. |
| `report.txt` | What was decided for each track, and the mix measured before and after. |

To try it without exporting anything:

```sh
regie --demo /tmp/trial && regie /tmp/trial
```

### Options

| Option | Effect |
|---|---|
| `-o`, `--out <folder>` | Where to write. Default: `regie` inside the folder of the stems. |
| `--bpm <tempo>` | Tempo of the song, 120 by default. The sound is not stretched; the tempo places the automation, so do not change it in the host afterwards. When it is given, the vocals are put in time. |
| `--align <%>` | Share of the way the vocals go to the grid, 50 by default; 0 for none. |
| `--plate <%>` | Share of the plate reverb Tôle put on the vocals, after the compressor: its "close vocal" start, a decay of two beats at the tempo of the song (between 0.9 and 2.5 s). 15 by default; 0 for none. |
| `--tone <l,lm,m,h>` | What the whole mix is given in the lows, the low mids, the mids and the highs, in dB (from −6 to 6): what holding it against a reference proposes. |
| `--no-takes` | Do not bring to one level the takes of a track made of several (a comp). By default, in a Bitwig project, each take of a vocal is brought to the level of the others by a step of the fader at the join (4 dB at most), then the fader follows. |
| `--breaths <dB>` | How far the fader of a voice comes down on each of its breaths, by automation points: they stay in the take, lower. 6 by default; 0 to leave them to Épure. The plugins are needed to find them. |
| `--reference <f>` | A song whose mix you like, to hold yours against: a file (WAV, or anything `ffmpeg` reads) or the name of a reference measured before. The comparison is printed after the report. |
| `--listen <name>` | Measures what the computer plays (a streamed song) and keeps it under that name; Enter to end. |
| `--tight <%>` | Share of the way the instruments that drift from the click go back to it, by a slight stretch, 100 by default; 0 for none. |
| `--grid 8\|16` | Grid for the timing: eighth or sixteenth notes (the default). |
| `--voice <style>` | Treatment of the vocals: `natural` (default), `modern`, `vintage`, `intimate`, `spoken`. |
| `--amount <%>` | How much of that treatment, 100 by default, from 0 to 150. |
| `--tune <%>` | Share of the way the notes go to their scale in Tessiture, 50 by default; 0 leaves Tessiture out. |
| `--key <note>` | Major scale of the vocals, by its tonic (`E`, `F#`, `Bb`); a minor song is given by its relative major. By default, read from what is sung. |
| `--no-plugins` | No Tessiture, Épure or Relief on the tracks. |
| `--role <word>=<role>` | Role of the tracks whose name holds this word, when the name does not say it. Roles: `lead`, `backing`, `kick`, `snare`, `drums`, `bass`, `guitar`, `keys`, `other`. Can be given several times. |
| `--ride all\|lead\|none` | Fader moves: on every track (default), on the lead vocal only, or none. |
| `--ride-depth <%>` | How far the moves go, 100 by default (±3 dB on the vocal, ±1.5 dB elsewhere), from 50 to 200. |
| `--no-filters` | No high-pass filters. |
| `--no-eq` | No cuts to make room for the vocal and the kick drum. |
| `--pan <word>=<place>` | Pan of the tracks whose name holds this word: `L` or `R` and 0 to 100 (`L40`, `R60`), or `C`. The others are placed around it. |
| `--no-pan` | Everything stays in the middle, except the pans asked for. |
| `--no-thin` | No cuts where several tracks pile up in the same band. |
| `--no-depth` | Backing vocals and keys as bright as the rest. |
| `--peak <dB>` | Where the highest peak of the mix is put, −6 dBFS by default. |
| `--project <file>` | Mixes a project saved by the host again from scratch; see below. |
| `--link` | Leaves the sound where it is: the project points at the files instead of holding a copy. |
| `--lang fr\|en` | Language of the report. Default: that of the system. |

### Roles

A role is read from the words of the file name, in English or in French: `Kick`, `Grosse caisse`,
`Snare`, `OH`, `HiHat`, `Batterie`, `Bass`, `Basse`, `Gtr`, `Guitare`, `Piano`, `Synth`, `Nappe`,
`Vox`, `Voix`, `Chant`, `Lead`, `BV`, `Chœurs`, `Double`… An instrument wins over "lead" beside it
("Lead Guitar" is a guitar), and a backing vocal over a vocal. A name that says nothing gives the
role "other", unless nearly all of the sound sits under 180 Hz: the track is then taken for a bass,
or for a kick drum if it comes in short hits, and the report says the role was guessed.

The reading is tolerant: a role word is found next to a number or a name (`voix_Philippe`,
`Voix2`, `voie2`), and one slip of the finger in a word of five letters or more is forgiven
(`guiatre`, `Vocla`), in which case the report says the role was read from a near word.

**Check the roles in the report first.** Everything else follows from them.

## What it decides, and on what grounds

1. **High-pass filters.** The corner goes half an octave under the centre of the lowest third of
   an octave that holds some of the energy of the track (0.3 %), and never above 100 Hz. Bass and kick
   drum get none; a voice is cleaned under 80 Hz whatever it holds there. 100 Hz at 12 dB per
   octave on everything but bass and kick is the rule of De Man and Reiss (2013); Pestana and Reiss
   (2014) found no ground for filtering every track alike, hence a corner that follows the track.
2. **Balance.** The loudness of each track is measured after ITU-R BS.1770, in the variant Pestana,
   Reiss and Barbosa (2013) found closer to what listeners hear on single tracks (a shelf of 10 dB,
   blocks of 300 ms). Tracks start equally loud, which listeners rated close to a manual balance
   (Mansbridge, Finn and Reiss, 2012), with the mean offsets measured on 64 mixes by engineers
   (De Man, Leonard, King and Reiss, 2014): bass +1.5 LU against the average track, kick −2,
   snare −6, rest of the drums −1.5. That study found these not significantly different from one
   another, with 3.5 to 6 LU between engineers: they are a place to start from.
3. **The lead vocal** is put level with the sum of everything else while it sings (0 LU):
   "on average the vocals are equally loud to the sum of all other tracks" (Pestana and Reiss);
   the 2014 study measured −2.7 ± 1.6 LU against the whole mix, which is +0.6 LU against the rest.
4. **Room for the vocal.** Where another track comes within 6 dB of the vocal in a third of an
   octave between 300 Hz and 5 kHz while both play, it gets one cut there: half of the excess,
   3 dB at most, with a Q of 2. The same between kick and bass from 40 to 160 Hz. The balance is
   then set again. The depth is that of De Man and Reiss, the Q that of Hafezi and Reiss (2015).
5. **Fader moves on the vocal.** Vocals are "kept at a constant loudness differential to the
   backing elements" (Pestana and Reiss): the loudness of the vocal against its backing is read
   over 3 seconds all along the song, and the fader takes back 70 % of what it wanders by, ±3 dB
   at most. Between two phrases it travels to where the next one needs it. The curve is written as
   a few points on half decibels, as a hand would have drawn it. With `--ride all`, the other
   tracks are evened out around their own level (40 %, ±1.5 dB), without becoming louder or
   quieter on the whole.
6. **Pans, from the spectra.** Kick, snare, bass and lead vocal stay in the middle, as do wide
   stereo files and tracks with more than half of their energy under 200 Hz, which to one side
   would tilt the low end. The others are placed one by one, the loudest first, each on the side
   where it covers less of what already plays, band by band: two tracks that share a range end
   up apart, whatever their roles. Where neither side is clearer, the track goes to the one that
   carries less, so that both sides weigh the same (hit records keep them within 0.8 dB, Pestana
   and Reiss). A wide file that already leans to a side counts there. The report says why a
   track stayed in the middle. **The person who mixes has the last word**: `--pan word=L40`, or
   a drag on the pan in the window (a double click gives the choice back), fixes a track, and
   the others are placed around it.
7. **Level of the whole.** Every fader moves by the same amount so that the mix peaks at −6 dBFS.
   Faders and cuts are on half decibels.

The figures are in `Rules`, in `src/mix.rs`, each with its source; those that have none are marked
as a choice: the offset of the backing vocals (−3 LU), what a role loses when several tracks play
it, the bands and the margin of the masking rule, the share of the ride, the widths of the pans,
the peak of the mix.

The vocal against its backing, as given in the report, is measured on the sound that is written:
the lead vocals and the rest are rendered apart, and what is heard has the last word on the fader
of the vocal.

## The spectrum, the pans and the depth

Beyond the cuts that make room for the vocal and the kick drum:

- **A track to one side covers the middle less.** The pans are decided before the cuts, and a
  track counts for up to 3 dB less against the vocal when it is hard to a side. That a sound masks
  less from another direction is established; this figure for two speakers is a choice.
- **Pile-ups.** Where a third-octave band of the mix, between 120 Hz and 6 kHz, stands more than
  4 dB above the bands an octave around it, with at least two tracks each bringing a quarter of
  it, the track that matters least there is cut by half of what goes over, 2 dB at most, never
  the lead vocal. Choices.
- **Depth.** Backing vocals and keys are put behind: their top is turned down by 1.5 and 1 dB
  above 8 kHz, on top of their lower level. Without a reverb, which Régie does not place, this is
  all the depth there is.

## The window

`regie-gui` does the same work in a window. Drop the folder of the stems on it (or open it from
the button): each track shows its role, which you can set right from a list, its fader, its pan,
its plugins and filters, and the moves of its fader along the song. The settings are on the left,
in groups that fold at a click on their title (the whole panel hides too), and every change works the mix out again. Under the figures of the mix, three tabs: **Tracks**, **Remarks** (what to know or to check, with their count) and **Reference**. In a narrow window each track takes two lines instead of being cut off; `REGIE_ZOOM=1.25 regie-gui` makes everything larger. At the bottom, **play the mix before and
after** at the same loudness (Space plays, Tab switches, a click on the view of the song or ← → moves the playback, Home goes back to the start; a sign says whether what you hear already follows the settings shown), and write the project.
The window is in French or in English, and "Trial song" loads the synthetic song to try it on.

## Hearing each decision

Judging a mix as a whole does not tell what pleases or not. In the window:

- the **headphones beside a setting** play the mix **without** that one decision (the plate, the
  tuning, the fader moves, the tape on the master…), at the same loudness: at the bottom,
  "Without" and "With" take the place of "Before" and "After", and Tab switches between them at
  the same place in the song;
- the **headphones at the end of a track** play it alone: "Raw", as its file is, and "Treated",
  as it enters the mix (plugins, filters, fader, pan), at the same loudness;
- a banner says what is heard; "Back to the mix" or Esc gives "Before / After" back. If a
  setting changes meanwhile, what is heard is made again from the new mix.

Each step of the treatment of a track (timing, tuning, cleaning, compression, plate) and the tape
on the master are kept in memory: changing a setting only redoes what depends on it. On a project
of two four-minute tracks, the first mix takes some twenty seconds, a mix "without the plate" six.

### The plate follows what plays behind the voice

With nothing to cover it, the same reverb is heard much more: an intro where the voice is alone
sounds drowned with the share that suits it once the guitar has come in. So Régie reads the
level of the backing along the song and brings the share of plate down where it falls silent
(`--plate-alone`, 50 % by default: a plate of 15 % goes down to 7.5 %), then back up within two
or three seconds when it returns. In the project it is an automation of the "Mix" control of
Tôle, on the track of the voice: it can be drawn again by hand. At 100 %, the share stays the
same everywhere.

### Playing with the hand on the strings

A guitar whose thumb beats the time on the strings, a slapped bass: short blows, ten to twenty
decibels above the notes, and uneven. The usual compressor, slow, lets them through and pulls
down the notes that follow. Régie counts these blows; if there are some (at least thirty a
minute, 8 dB above the notes, 3 dB between a loud blow and a usual one), Relief is set another
way: reading the peaks, 3 ms ahead, an attack of 0.5 ms, a release of 60 ms, a ratio of 6:1, its
threshold on a usual blow. The usual blows and the notes stay as played, the blows that are too
loud are brought near the others. As they were what set the peak of the mix, the whole mix gains
loudness, and the tape on the master is driven less.

### Two microphones on one instrument

A guitar under two microphones gives two tracks of one performance: one a little late, its
microphone being further away, and sometimes the other way up. Added as they are, their lows do
not add up, or cancel. Régie compares the tracks of one role: if their attacks follow each other
at a steady delay under 5 ms, they are two microphones. The late track is then moved earlier,
and turned over if it is upside down; the project plays that corrected file. The two are
stretched as one when they are brought back to the click, get the same fader ride, are not
thinned against each other, and go one to each side (at 50%): their lows, back in phase, stay in
the middle. A pan asked for on either of them wins.

### The drone of the low mids

Between 150 and 350 Hz, a band that stands more than 4 dB above the slope of the track's own
spectrum is cut by half of what it stands out by, 4 dB at most, with a wide bell. Only sounds
that fill the spectrum are concerned: a single note or a drum is not a drone. Neither the voices,
nor the bass, nor the kick drum. `--no-eq` takes it away.

### An instrument alone

Without a voice, and with a single instrument (one track, or its two microphones), the plate
Tôle goes on it, at the share a voice keeps where nothing plays behind it (`--plate` ×
`--plate-alone`).

## The master: Bobine

The whole mix goes through Bobine, the tape machine, put and set on the master of the project
(`--master glue|clean|valves|none`, "glue" by default):

- **light glue**: 15 inches per second and the soft compressor before the tape;
- **clean tape**: 30 inches per second on modern tape, the most neutral;
- **valves**: the valve limiter before the tape, on its slow position.

The input is set as the "Auto" button of the plugin would, to the loud passages of the mix; the
output brings the peak back where it was asked. The tape rounds the peaks off: at the same peak
the mix sounds clearly louder (7 dB more on a very dynamic guitar and vocal with "glue", 5 with
"valves", 3 with "clean"). It is a colour, to be judged by ear with the headphones of the
setting. In a Bitwig project opened again, the devices that sat on the master stay switched off,
and Bobine comes after them.

## For mastering

Régie does not master, but the **Mastering** tab and the end of the report say where the mix
stands before that step:

- the **spectrum of the mix** by thirds of an octave, from 25 Hz to 16 kHz: the proposed mix, the
  stems as they were, and the reference song if there is one;
- the **loudness** and what is missing to reach that of the services (−14 LUFS, true peak under
  −1 dBTP), with what a limiter would have to take off to get there: up to 3 dB it is not heard,
  beyond 6 the peaks are better held in the mix;
- the **true peak**, read between the samples, and the headroom left;
- the **dynamics** (range of the loudness, height of the peaks);
- the **tonal balance**: against the reference song, or failing that the fall of the spectrum
  against that of commercial records (about 2 dB an octave by thirds of an octave; Pestana et
  al., 2013);
- the **stereo**: holding in mono, width of the lows;
- the order of the devices on the master, and the export.

These are measures and customs, not a judgement.

## Vocals in time

With a tempo given (`--bpm`, or the field at the bottom of the window), the vocals are **cut at
their silences and each piece slides towards the nearest line of the grid**, by the share asked
(`--align`, 50 % by default), with a fade of 5 ms on each side of a cut. In the project each piece
is a clip of its own on the track, which you can move again.

**The instruments are brought back to the grid** where they drift from it along the song
(`--tight`, "Instrument timing", 100 % by default). The drift is read from their starts, passage
by passage (12 s around each instant); the sound is slid by as much with a stretch of less than
one percent that keeps the pitch (WSOLA): each stroke keeps its place among its neighbours, it is
the whole passage that comes back to the click. The vocals are not stretched: their pieces go
with the instruments they were sung against. The project then plays a copy of the track put back
in time, written in the folder `timed`; a drift that stays under 10 ms is left alone.

- No vocal is stretched. Only what is separated from its neighbours by a deep dip of the level
  moves: words and phrases, not the syllables inside a held phrase, which sliding would break.
  Inside a phrase, the time of each note can be moved in Tessiture.
- A start already within 10 ms of its line is left alone, and one further than 35 % of the step
  (80 ms at most) is taken for sung between the lines on purpose.
- The grid is not taken on trust: its step comes from the tempo, but where its lines fall is read
  from what the other tracks play. **If they do not play on a grid of that tempo, nothing is
  moved** and the report says so. A song recorded without a click, whose tempo drifts, is
  therefore left alone.

## Plugins, set

Régie links the code of **Tessiture, Épure, Relief, Tôle and Bobine** themselves. The sound of a track goes
through them here, with the settings that are then written to the project as CLAP plugins with
their state: what is measured and played back in the window is what they do. In the host they
open on those settings, to adjust or to switch off.

- **Lead and backing vocals**: Tessiture (the notes are brought towards their scale by the share
  asked with `--tune`; the scale is the one given with `--key` or chosen in the window, otherwise
  the major one, or its relative minor, that holds at least four fifths of what is sung,
  otherwise every semitone: a wrong note then stays wrong, on its nearest semitone), then Épure (noise, breaths, sibilants,
  pops, mouth clicks), then Relief, then the equaliser.
- **Bass, guitars, keys**: Relief, only if the level of the track ranges widely (6 dB for a bass,
  10 dB for the others, between what it is above nine tenths and one tenth of the time).
- **Drums**: no plugin. A compressor set blind would blunt their attacks.

The threshold of Relief is found on the sound so that the loud moments lose what is asked, and
what the loudness loses is given back as make-up gain, to the half decibel.

A **vocal style** chooses the cleaning, the compression and the colour (`--voice`), and
`--amount` how much of it:

| Style | Épure: noise, breaths, sibilants | Relief | Equaliser |
|---|---|---|---|
| `natural` | 6, 4, 4 dB | Velvet, 2.5:1, 3 dB off | nothing |
| `modern` | 12, 9, 8 dB | Clean, 4:1, 6 dB off | −2 dB at 300 Hz, +2 dB at 4 kHz, +3 dB above 10 kHz |
| `vintage` | 6, 6, 6 dB | Vintage, 3:1, 4 dB off | +1.5 dB below 150 Hz, +1.5 dB at 2.5 kHz, −1.5 dB above 9 kHz |
| `intimate` | 9, 0, 5 dB | Velvet, 3:1, 5 dB off, valleys up by 3 dB | −2 dB at 250 Hz, +2.5 dB above 12 kHz |
| `spoken` | 12, 12, 6 dB | Clean, 5:1, 7 dB off | −2 dB at 250 Hz, +2 dB at 3 kHz |

**These figures are choices of mine.** They are a starting point of the kind a vocal chain
offers, not the result of listening tests. Compared with a commercial
vocal suite, there is no reverb, delay, doubling, harmony or saturation: none of these plugins
does that, and Régie does not write the state of plugins it cannot run.

Tessiture only plays its corrections if the host runs at the sample rate of the file, and its
state holds the whole take: a project grows by about the size of each vocal file.

## Mixing a saved project again

`regie --project song.dawproject` takes a project the host exported (in Bitwig Studio: File ›
Export Project…, DAWproject) and mixes it again from scratch, at the tempo of the project. In the
window, open or drop the `.dawproject` file, or the folder it is in: the folder of a Bitwig
project will do as soon as the export is saved there. The `.bwproject` file of Bitwig itself is
not read, and the recordings of the `recordings` subfolder are not stems to mix: they are raw
takes, without their place in the song.

- **Tracks that play and hold sound** are laid flat, one file each from the start of the song,
  and mixed. Their devices, fader, pan and automation are replaced by what Régie decides.
- **Muted tracks stay muted**, with everything they carry.
- **Tracks of notes** cannot be heard here and are left as they are: bounce them to sound first.
  One whose bounce plays beside it (a track named `^` and its name, as Bitwig names a bounce) is
  muted, so that the two are not heard together.
- **The devices of the master** are kept, switched off.
- A track whose sound the host stretches, or loops, is left as it is, and the report says so.

The result goes to a new folder beside the project (`song Régie mix`), with the flat stems, the
two files to compare and the report. **Nothing is written over**: neither the project read, nor a
result that is already there. Bitwig Studio does not export the state of its own devices (Sampler,
Reverb…), only that of plugins: on the tracks left alone they come back with default settings.

## Limits

- **Nothing is judged by ear.** The tool brings a mix to where the measures say it is balanced.
  In the published listening tests, automatic balances and pans came close to those of engineers
  on short excerpts; the constrained masking equalisers made no noticeable difference; none of
  these tests covers a whole song with its automation.
- **No compression, no reverb, no sends, no groups.** Only faders, pans, filters and fader moves.
- **The roles come from the names.** A wrongly named track is wrongly mixed.
- **The pan law of the host is not known to the tool.** `after.wav` is rendered with a constant
  power law that leaves the middle untouched. If the host lowers a panned track instead, the
  tracks on the sides come out up to 2.5 dB quieter there than in `after.wav`.
- **The equaliser is written as the generic one of the format.** How the host maps it to its own
  device is up to the host; the cuts are wide and shallow, so a small difference in shape matters
  little, but it has not been checked.
- **Masking is worked out from the power of each track in thirds of an octave**, as if tracks
  simply added up. Two microphones on one instrument do not.
- **The tempo is fixed.** The automation is placed in beats at the tempo given; a song with tempo
  changes, or a project whose tempo is changed afterwards, puts it out of place.
- WAV files only (PCM of 8 to 32 bits, or floating point), all at the same sample rate, one or two
  channels (more are cut down to the first two). The archive holds 4 GB at most: above, use
  `--link`.

## Installation from source

Requirements: a recent [Rust](https://rustup.rs) (it is built with 1.100; the command line alone,
`--no-default-features`, builds with 1.88), the development files of ALSA, X11 and
OpenGL that the plugins themselves need, and **the sources of the five plugins in folders beside
this one** (`../tessiture`, `../epure`, `../relief`, `../tole`, `../bobine`): Régie runs their
code. Without them, build with `--no-default-features --features gui`: no plugin is then run or
written.

```sh
mkdir plugins && cd plugins
for name in tessiture epure relief tole bobine regie; do
    git clone https://github.com/r3dlight/$name.git
done
cd regie
packaging/install.sh          # `regie` and `regie-gui` in ~/.cargo/bin, and a launcher in the menu
```

For the host to load them from the project, the plugins themselves are installed as CLAP, each
from its own folder (see its README).

## Development

```sh
cargo test                    # the tests
cargo run --release -- --demo /tmp/trial && cargo run --release -- /tmp/trial
```

`src/mix.rs` holds the decisions and their figures; `src/loudness.rs`, `src/spectrum.rs` and
`src/filters.rs` the measures; `src/roles.rs` the reading of the names; `src/dawproject.rs` and
`src/zip.rs` the project file; `src/report.rs` the report in both languages; `src/demo.rs` the
synthetic song.

## A shaky or fragile voice

On every held note (0.35 s at least), Régie reads what the pitch does around its centre, the slow
drift left out, and tells apart:

- a regular **vibrato** of 4 to 7 Hz, up to a semitone each way: left as it is;
- a **bleat** (regular but faster than 7 Hz), a vibrato **too wide**, or a pitch that **wavers**
  with no period: brought down in Tessiture, by its per-note "Vibrato" control. A note always
  keeps at least 40 % of its movement;
- a **level** that shakes by more than 1 dB on the note: counted, not corrected.

`--steady` ("Steady the shaking", 50 % by default) is the share of that reduction that is made.
`--warmth` ("Warmth if fragile", 1.5 dB by default, 3 at most) is the most the voice is given at
220 Hz: the dose follows the share of shaking notes, nothing for a steady voice, all of it from
40 %. The track and the report say how many notes shake and what was done. The thresholds are
choices, not standards; the slow drift of a note is left alone.

## Reference song

Régie can hold the mix against a song whose sound you like. It measures four things of it: how
the sound is shared out from the lows to the highs (by third of an octave, from 50 Hz to
12.5 kHz), the stereo width, the dynamics (how far the loudness ranges along the song) and how
high the peaks stand. The overall level does not count. Only these figures are kept, in
`~/.local/share/regie/references`; the sound never is. A reference measured once serves every
project.

Two ways to measure it, in the window (the "Reference" tab) as on the command line:

- **a file** you own (`--reference song.flac`);
- **listening to what plays** (`--listen "Name of the song"`, the "Listen to what plays" button):
  start listening, play the song in your streaming player, end. The sound is taken at the output
  of the computer through `parec` (PipeWire or PulseAudio). Turn off loudness normalisation in the
  player, and let nothing else play meanwhile.

The comparison says where the mix differs, by zone and to the half decibel, then proposes what
would bring it closer: one filter per zone (shelf under 110 Hz, bells at 250 Hz and 1.4 kHz,
shelf above 4.5 kHz), the same on every track, and deeper or shallower fader moves. Each proposal
is applied or turned down (buttons in the window, `--tone` on the command line); nothing changes
without that. A proposal is a step of 3 dB at most: the mix is measured again and what is left
is proposed again. In the window each proposal says where it stands: "Proposed", "Applying…" while the mix is worked out, "In the mix" (with the gap before and now, and an "Undo" button) or "Turned down"; "Undo all" takes out all that was applied. The width and the peaks are told, with no proposal. A gap under 1.5 dB is not reported. A mix before mastering has higher peaks than a
released song: that is expected.

## Sources

- ITU-R BS.1770-4, *Algorithms to measure audio programme loudness and true-peak audio level*;
  EBU Tech 3341.
- P. Pestana, J. Reiss, Á. Barbosa, "Loudness measurement of multitrack audio content using
  modifications of ITU-R BS.1770", AES 134, 2013.
- P. Pestana, J. Reiss, "Intelligent audio production strategies informed by best practices",
  AES 53rd conference, 2014.
- B. De Man, B. Leonard, R. King, J. Reiss, "An analysis and evaluation of audio features for
  multitrack music mixtures", ISMIR 2014.
- B. De Man, J. Reiss, "A knowledge-engineered autonomous mixing system", AES 135, 2013.
- S. Mansbridge, S. Finn, J. Reiss, "Implementation and evaluation of autonomous multi-track fader
  control", AES 132, 2012; "An autonomous system for multitrack stereo pan positioning", AES 133,
  2012.
- E. Perez-Gonzalez, J. Reiss, "Automatic mixing: live downmixing stereo panner", DAFx-07.
- S. Hafezi, J. Reiss, "Autonomous multitrack equalization based on masking reduction", JAES 63,
  2015.
- D. Ward, J. Reiss, C. Athwal, "Multitrack mixing using a model of loudness and partial
  loudness", AES 133, 2012.
- [DAWproject](https://github.com/bitwig/dawproject), version 1.0.

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE).
