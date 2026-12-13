# Broadcast design spec

The finals broadcast's overlays look like sports broadcast graphics: flat,
dense, exact, and still until something happens. This page is the system every
overlay, the director console's on-air preview and the restyled resolver follow.
The tokens are [`broadcast-design/tokens.css`](broadcast-design/tokens.css); the
key frames are drawn from them by
[`broadcast-design/keyframes.html`](broadcast-design/keyframes.html) and
[`keyframes.js`](broadcast-design/keyframes.js), and rendered by
[`broadcast-design/render.mjs`](broadcast-design/render.mjs).

## The frame

Every overlay is a transparent 1920x1080 page that never scales. Nothing is
drawn outside the safe area, 64 px from the left and right edges and 48 px from
the top and bottom. The bottom bar (64 px) is in every contest scene; the clock
is always on screen while the contest runs.

Broccoli draws everything that comes from contest data, team video included: the
program overlay page plays team feeds itself (WebRTC from the media relay) in
the slots below. OBS lays only what comes from its own cameras under the
overlay.

| Scene                                  | The overlay draws                                                                                                                                      | Team feeds the overlay plays                                         | OBS cameras under it                                          |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- | ------------------------------------------------------------- |
| Main board                             | board 1280x864 at (64, 48), ticker 480 wide at (1376, 48), bottom bar                                                                                  | none                                                                 | hall full frame; MC picture-in-picture 480x270 at (1376, 632) |
| Rows around a team                     | as Main, the board showing the 12 rows around a featured team, marked with a brand bar                                                                 | none                                                                 | as Main                                                       |
| Frozen board                           | as Main with pending cells, the 封榜 badge in the board header, the bar's freeze block in pending blue, and a ticker naming only that a team submitted | none                                                                 | as Main                                                       |
| Team focus                             | name bar 1280x56 at (64, 784), team card 480x578 at (1376, 342), bottom bar                                                                            | screen 1280x720 at (64, 48), webcam 480x270 at (1376, 48)            | none                                                          |
| Team focus, frozen                     | name bar, team card 480x872 at (1376, 48), bottom bar                                                                                                  | webcam 1280x720 at (64, 48); no screen                               | none                                                          |
| Split 4                                | a name bar across the foot of each slot, bottom bar                                                                                                    | four screens 782x440 at (170, 48), (968, 48), (170, 504), (968, 504) | none                                                          |
| Split 4, frozen                        | as Split 4                                                                                                                                             | four webcams in the same slots                                       | none                                                          |
| Problem stats                          | table 1180 wide at (64, 48), bottom bar                                                                                                                | none                                                                 | analyst 580x326 at (1276, 48)                                 |
| Studio                                 | scoreboard strip 1792x48 at (64, 48), lower third, bottom bar                                                                                          | none                                                                 | studio full frame                                             |
| Pre-show                               | title, countdown to the start and format line above where the bar sits                                                                                 | none                                                                 | venue full frame                                              |
| Lower third                            | name and role block above the bar at (64, 856)                                                                                                         | none                                                                 | studio                                                        |
| Full-screen card (first solve, paused) | a flat scrim over the frame, a 1200 px card centred                                                                                                    | none                                                                 | any                                                           |
| Ceremony                               | a 10-row resolver board 1280 wide at (320, 112), the moment band 1280x216 at (320, 816) naming the team being resolved or the medal won                | none                                                                 | stage full frame                                              |
| Hold                                   | the whole frame, the clock running                                                                                                                     | none                                                                 | none                                                          |

From the freeze until the reveal no team screen is on air: every scene that
plays screens swaps them for webcams, and problem stats show the counts as the
board froze them, labelled 封榜前.

## Type

- Two faces, self-hosted with the overlay bundle: Barlow Condensed for Latin and
  figures (tabular figures on, so clocks and penalties never jitter), Noto Sans
  SC (the Source Han Sans design) for Han. Both are OFL and ship from npm
  (`@fontsource/barlow-condensed`, `@fontsource/noto-sans-sc`), about 4 MB per
  Han weight split by unicode range.
- Weights 400 and 600 only; 600 is the heaviest the web SDK lets Han text take.
- Four text sizes and nothing between them: 28, 36, 48 and 72 px. 28 px at 1080p
  is 12.3 CSS px on a phone held in landscape (844 px wide), the platform's
  floor for Han text, so nothing on air is smaller. A fifth, display size (144
  px) sets the single glyph of a full-screen card or the ceremony band (a
  problem letter, a rank, 金, 停) and nothing else.
- An overlay never swaps faces on air: it loads both faces
  (`font-display: block`, then `document.fonts.load` for the glyphs of every
  name it holds) before it reports itself ready, and it shows nothing until
  then.
- Names never shrink to fit. A team name truncates with an ellipsis at its
  column; where a column is narrow (the ticker, the studio strip) the overlay
  uses the roster's short names for school and team, so a row never truncates
  there.

## Colour

Tinted near-black panels (`--bc-ink`, never pure black) and off-white text
(`--bc-paper`), three text levels and one hairline colour. One brand colour,
`--bc-brand`, used flat on blocks (the bar's title, a name bar's rank, a card's
top rule, a featured row's bar), never as text, glow or gradient.

Verdict colours mean the same on every surface. Contrast is `--bc-paper` (or the
named ink) on the fill:

| Token                              | Meaning                                      | Text on it     | Against the panel                      |
| ---------------------------------- | -------------------------------------------- | -------------- | -------------------------------------- |
| `--bc-first` with `--bc-first-ink` | first to solve                               | 7.2:1          | 16:1, the brightest thing on the board |
| `--bc-solved`                      | solved                                       | 4.7:1          | 3.5:1                                  |
| `--bc-rejected`                    | tried, not solved                            | 5.1:1          |                                        |
| `--bc-pending`                     | submitted after the freeze, result hidden    | 4.7:1          |                                        |
| `--bc-judging`                     | submitted, not judged yet (live ticker only) | secondary text |                                        |

First to solve is the loudest state: a pale fill with dark green ink, 4.6:1
against solved, so it reads apart from a solve at a glance and after a 720p
downscale. On the first-solve card the problem letter sits on the same pale
fill.

The board reads without colour, by sign:

| Cell  | Meaning                                 |
| ----- | --------------------------------------- |
| `+`   | solved on the first try                 |
| `+N`  | solved after N rejected tries           |
| `−N`  | N rejected tries, not solved            |
| `?N`  | N tries after the freeze, result hidden |
| empty | not tried                               |

A frozen cell shows only what was submitted after the freeze. The tries rejected
before it are on the team card and the MC page, not in the 48 px cell:
Broccoli's own board (`IcpcScoreboard`) shows both, `-3 (4)`, on two lines,
which a broadcast row of 13 problems at 28 px cannot hold. Both boards read the
same two fields of the standings, so they never disagree, only differ in how
much of it a cell shows.

The team card has room for both counts, so a frozen cell there reads `I−4 ?1`:
four tries rejected before the freeze, one after it, result hidden. Otherwise it
uses the board's encoding with the problem's letter in front (`A+`, `J?2`), on
the same fills.

Medal lines are 2 px rules under the last row of each medal (`--bc-gold`,
`--bc-silver`, `--bc-bronze`). At the ceremony a medal is a band over the board,
not a card that hides it: the glyph block (金, 银, 铜) is the medal's colour,
and the team's row on the board carries a 16 px bar of the same colour.

No gradients, no shadows (rules are borders or a pseudo-element, never
`box-shadow`), no glow, no blur. The full-screen card's dim is a flat scrim.

## Shape and space

An 8 px grid. Panels are solid rectangles with a 2 px radius at most, sitting on
the video like a scorebug, left-aligned. Rows are 64 px, headers 48 px; the rank
column takes three digits. Hairlines are 2 px, since a 1 px line vanishes when
Bilibili scales 1080p to 720p. No card sits inside a card; no icon decorates a
label. Each fact appears once per scene: in team focus the name bar carries the
name and school and the card does not repeat them; the rank is on the card, not
again on the name bar.

## The clock

The bar's clock counts the contest's time left, labelled 剩余, as ICPC boards
do, and the freeze block counts down to the freeze (距封榜). While the contest
is paused the clock stops and reads 已暂停 with the time left at the pause; the
paused card says so and why.

## Motion

Transform and opacity only, one easing (`--bc-ease`, ease-out, no overshoot):

- 200 ms: a ticker entry arriving, a lower third's text.
- 300 ms: a board row moving to its new rank, a panel entering or leaving.
- A solve lights its cell once: a `--bc-paper` layer over the cell starts opaque
  and fades out over 900 ms, and nothing else on the board moves.
- 1200 ms: the medal moment at the ceremony, the only large animation.

Nothing loops, nothing pulses, nothing moves while nothing happens. Video runs
at 30 fps, so no motion is shorter than 100 ms (three frames). Overlays ignore
the operating system's reduced-motion setting, since one on the OBS machine
would silently change the show; the console and the MC page follow it.

## Copy

Chinese first, short labels
(排名, 题数, 罚时, 最新提交, 封榜中, 首个通过, 已提交), no emoji, no exclamation
marks. English is the same layout with the same sizes (the `main-en` frame).
Every number comes from the feed; no decorative figures, sparklines or hero
metrics. The stats bar is drawn from the solved count over the team count.

## Key frames

Rendered at 1920x1080 and as a phone shows them (landscape full screen, portrait
inline). The renders live in the project files under `broadcast/design/`;
regenerate them with
`node docs/plans/broadcast-design/render.mjs --fonts <node_modules>`.

| Frame                              | Checks it carries                                                                                                               |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `main`                             | 12 rows and 13 problems at 28 px; the longest team name truncates in the board, never in the ticker; first solves; a medal line |
| `main-en`                          | the English labels and Latin school names in the same columns                                                                   |
| `around`                           | ranks 114 to 125: three-digit ranks, a featured row, the bronze line                                                            |
| `frozen`                           | `?N` cells, the 封榜 badge, the ticker without verdicts, the bar's freeze block                                                 |
| `focus`                            | a two-line team name, the card's encoded cells, the last runs                                                                   |
| `focus-frozen`                     | the webcam in the screen's place, the taller card, `I−4 ?1` cells, a pending run                                                |
| `split`, `split-frozen`            | name bars with the longest school names; webcams after the freeze                                                               |
| `stats`                            | 13 problems, an unsolved problem, a truncated first solver                                                                      |
| `studio`, `preshow`, `lower-third` | the strip, the countdown, the name block                                                                                        |
| `first-solve`, `paused`            | the full-screen cards and the display glyph, read in the portrait player                                                        |
| `resolver`, `medal`                | the ceremony board with the moment band; the band reads in the portrait player while the board stays visible                    |
| `hold`                             | the full-frame card                                                                                                             |

A team's screen at 1280x720 is not legible code on a phone at any size the frame
allows (a 14 px editor font at 1080p is under 6 CSS px on a phone). Team focus
shows the team at work, and the commentary carries the content.

## Review checklist

Every overlay pull request is checked against this list, with renders at 1080p
and phone size, in zh-CN and English, and with the longest names in the roster:

1. Only tokens: no colour, size, duration or easing outside `tokens.css`.
2. No gradient, `box-shadow`, glow, blur, ring or rounded card; no translucent
   panel but the full-screen scrim.
3. No text under 28 px; no `uppercase` or tracking; weights 400 and 600 only.
4. Motion is transform and opacity, one easing, no bounce, nothing looping.
5. Every number from the feed; nothing decorative.
6. Verdict colours used only for verdicts.
7. Long names truncate or use short names; nothing overflows the safe area.
8. It reads at phone size in landscape.
9. Nothing shows a post-freeze result before the reveal, and no screen plays
   from the freeze to the reveal.

## Portrait

Decided: the full board is landscape-only, and there is no separate portrait
board. In Bilibili's inline portrait player the frame is 390 px wide and 28 px
becomes 5.7 CSS px, so the rows and the ticker are for landscape and full
screen. The moments a viewer must not miss carry their facts in large type so
they read in the portrait player too: the first-solve card (kicker 48, headline
72, glyph 144), the paused card (headline 比赛暂停 at 72, the reason as kicker),
and the ceremony's moment band (glyph 144 in a 216 px block, kicker 48, team at
72, school and members at 36). A first solve in the ticker is always also taken
as the first-solve card, so the ticker never holds a moment on its own.

## Still to check

- The frames next to a real Bilibili player in the private test room (the Phase
  1 rehearsal), and against the venue's real roster.
- The brand colour is a placeholder from Tsinghua purple until the organisers
  name THUPC's.
