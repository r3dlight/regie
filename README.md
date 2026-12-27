# Régie

*English · [Français](README.fr.md)*

A command-line tool for Linux that **reads the stems of a song and proposes a mix**: a fader and a
pan for every track, high-pass filters, a few cuts that make room for the vocal, and fader moves
that hold the vocal against what plays behind it. It writes the result as a **DAWproject** file,
which Bitwig Studio opens as an ordinary project: every decision is a fader, an equaliser band or
an automation point that can be moved by hand.

It works offline, on the whole song at once. It does not judge whether a mix sounds good: it
brings the tracks to a balanced starting point by the measures of the published research on
mixing, and leaves the taste to the person who mixes.

## Project status

Régie is new. What has been verified so far:

- By the automated tests (40): the loudness measure against the test signal of EBU Tech 3341 and
  the coefficients printed in ITU-R BS.1770, the filters, the reading of WAV files, the archive,
  and the decisions on a synthetic song of nine tracks.
- The project file validates against the XML schema of DAWproject 1.0 (`xmllint`), and its archive
  is read by `unzip` and by Python.
- **It has never been opened in Bitwig Studio, nor in any other host.** The layout of the file
  follows the example of the specification and what another converter writes for Bitwig, but
  whether the host reads the equaliser bands, and how it draws the automation, is not known yet.
- **It has only been run on a synthetic song**, made by the tool itself (`--demo`). No real
  multitrack went through it, and nobody listened to what it proposes.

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
| `--bpm <tempo>` | Tempo of the project, 120 by default. The sound is not stretched; the tempo places the automation, so do not change it in the host afterwards. |
| `--role <word>=<role>` | Role of the tracks whose name holds this word, when the name does not say it. Roles: `lead`, `backing`, `kick`, `snare`, `drums`, `bass`, `guitar`, `keys`, `other`. Can be given several times. |
| `--ride lead\|all\|none` | Fader moves: on the lead vocal (default), on every track, or none. |
| `--no-filters` | No high-pass filters. |
| `--no-eq` | No cuts to make room for the vocal and the kick drum. |
| `--no-pan` | Everything stays in the middle. |
| `--peak <dB>` | Where the highest peak of the mix is put, −6 dBFS by default. |
| `--link` | Leaves the sound where it is: the project points at the files instead of holding a copy. |
| `--lang fr\|en` | Language of the report. Default: that of the system. |

### Roles

A role is read from the words of the file name, in English or in French: `Kick`, `Grosse caisse`,
`Snare`, `OH`, `HiHat`, `Batterie`, `Bass`, `Basse`, `Gtr`, `Guitare`, `Piano`, `Synth`, `Nappe`,
`Vox`, `Voix`, `Chant`, `Lead`, `BV`, `Chœurs`, `Double`… An instrument wins over "lead" beside it
("Lead Guitar" is a guitar), and a backing vocal over a vocal. A name that says nothing gives the
role "other", unless nearly all of the sound sits under 180 Hz: the track is then taken for a bass,
or for a kick drum if it comes in short hits, and the report says the role was guessed.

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
6. **Pans.** Kick, snare, bass and lead vocal stay in the middle, as do stereo files and tracks
   whose weight sits under 200 Hz. The others go left and right role by role, the loudest first
   and each on the lighter side, so that both sides weigh the same (hit records keep them within
   0.8 dB, Pestana and Reiss).
7. **Level of the whole.** Every fader moves by the same amount so that the mix peaks at −6 dBFS.
   Faders and cuts are on half decibels.

The figures are in `Rules`, in `src/mix.rs`, each with its source; those that have none are marked
as a choice: the offset of the backing vocals (−3 LU), what a role loses when several tracks play
it, the bands and the margin of the masking rule, the share of the ride, the widths of the pans,
the peak of the mix.

The vocal against its backing, as given in the report, is measured on the sound that is written:
the lead vocals and the rest are rendered apart, and what is heard has the last word on the fader
of the vocal.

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

Requirements: [Rust](https://rustup.rs) 1.88 or later. Nothing else: the tool has no interface and
needs no system library.

```sh
cargo install --path .        # puts `regie` in ~/.cargo/bin
```

## Development

```sh
cargo test                    # the tests
cargo run --release -- --demo /tmp/trial && cargo run --release -- /tmp/trial
```

`src/mix.rs` holds the decisions and their figures; `src/loudness.rs`, `src/spectrum.rs` and
`src/filters.rs` the measures; `src/roles.rs` the reading of the names; `src/dawproject.rs` and
`src/zip.rs` the project file; `src/report.rs` the report in both languages; `src/demo.rs` the
synthetic song.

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
