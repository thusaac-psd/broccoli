# Broadcast design spec

The finals broadcast's overlays look like sports broadcast graphics: flat,
dense, exact, and still until something happens. This page is the system every
overlay, the director console's on-air preview and the restyled resolver follow.
The tokens are [`broadcast-design/tokens.css`](broadcast-design/tokens.css); the
key frames are drawn from them in
[`broadcast-design/keyframes.html`](broadcast-design/keyframes.html) and
rendered by [`broadcast-design/render.mjs`](broadcast-design/render.mjs).

## The frame

Every overlay is a transparent 1920x1080 page that never scales. Nothing is
drawn outside the safe area, 64 px from the left and right edges and 48 px from
the top and bottom. The bottom bar (64 px) is the one element present in every
scene but Hold; the clock is always on screen.

| Scene            | What the overlay draws                                                                                                                           | Video OBS lays under it                                              |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| Main board       | board 1280x864 at (64, 48), ticker 480 wide at (1376, 48), bottom bar                                                                            | hall camera full frame, MC picture-in-picture 480x270 at (1376, 632) |
| Frozen board     | as Main, pending cells, the 封榜 badge in the board header, the bar's freeze block in pending blue, the ticker naming only that a team submitted | as Main                                                              |
| Team focus       | name bar 1280x56 under the screen, team card 480x578 at (1376, 342), bottom bar                                                                  | screen 1280x720 at (64, 48), webcam 480x270 at (1376, 48)            |
| Split 4          | a name bar across the foot of each slot, bottom bar                                                                                              | four slots 782x440 at (170, 48), (968, 48), (170, 504), (968, 504)   |
| Problem stats    | table 1180 wide at (64, 48), bottom bar                                                                                                          | analyst camera 580x326 at (1276, 48)                                 |
| Lower third      | name and role block above the bar at (64, 856)                                                                                                   | studio camera                                                        |
| Full-screen card | flat scrim over the frame, a 1200 px card centred                                                                                                | any camera                                                           |
| Hold             | the whole frame, the clock running                                                                                                               | none                                                                 |

## Type

- Two faces, self-hosted with the overlay bundle: Barlow Condensed for Latin and
  figures (tabular figures on, so clocks and penalties never jitter), Noto Sans
  SC (the Source Han Sans design) for Han. Both are OFL and ship from npm
  (`@fontsource/barlow-condensed`, `@fontsource/noto-sans-sc`), about 4 MB per
  Han weight split by unicode range.
- Weights 400 and 600 only; 600 is the heaviest the web SDK lets Han text take.
- Four sizes and nothing between them: 28, 36, 48 and 72 px. 28 px at 1080p is
  12.3 CSS px on a phone held in landscape (844 px wide), the platform's floor
  for Han text, so nothing on air is smaller.
- An overlay never swaps faces on air: it loads both faces
  (`font-display: block`, then `document.fonts.load` for the glyphs of every
  name it holds) before it reports itself ready, and it shows nothing until
  then.
- Names never shrink to fit. A team name truncates with an ellipsis at its
  column; where a column is narrow (the ticker) the overlay uses the roster's
  short names for school and team, so a row never truncates there.

## Colour

Tinted near-black panels (`--bc-ink`, never pure black) and off-white text
(`--bc-paper`), three text levels and one hairline colour. One brand colour,
`--bc-brand`, used flat on blocks (the bar's title, a rank, a card's top rule),
never as text, glow or gradient.

Verdict colours mean the same on every surface:

| Token           | Meaning                                                | Text on it     |
| --------------- | ------------------------------------------------------ | -------------- |
| `--bc-solved`   | solved                                                 | white, 4.6:1   |
| `--bc-first`    | first to solve; also carries a 4 px off-white top rule | white          |
| `--bc-rejected` | tried, not solved                                      | white          |
| `--bc-pending`  | submitted after the freeze, result hidden              | white          |
| `--bc-judging`  | submitted, not judged yet (live board only)            | secondary text |

The board reads without colour: a solved cell shows `+` or `+N` (N rejected
tries before it), a rejected cell `−N`, a pending cell `?` or `N?`, as ICPC
broadcasts do. Medal lines are 2 px rules under the last row of each medal
(`--bc-gold`, `--bc-silver`, `--bc-bronze`).

No gradients anywhere, no shadows, no glow, no blur. The full-screen card's dim
is a flat scrim.

## Shape and space

An 8 px grid. Panels are solid rectangles with a 2 px radius at most, sitting on
the video like a scorebug, left-aligned. Rows are 64 px, headers 48 px.
Hairlines are 2 px, since a 1 px line vanishes when Bilibili scales 1080p to
720p. No card sits inside a card; no icon decorates a label.

## Motion

Transform and opacity only, one easing (`--bc-ease`, ease-out, no overshoot):

- 200 ms: a ticker entry arriving, a lower third's text.
- 300 ms: a board row moving to its new rank, a panel entering or leaving.
- A solve lights its cell once (900 ms from the verdict colour at full
  brightness to rest) and nothing else on the board moves.
- 1200 ms: the medal moment at the ceremony, the only large animation.

Nothing loops, nothing pulses, nothing moves while nothing happens. Video runs
at 30 fps, so no motion is shorter than 100 ms (three frames).

## Copy

Chinese first, short labels
(排名, 题数, 罚时, 最新提交, 封榜中, 首个通过, 已提交), no emoji, no exclamation
marks. Every number comes from the feed; no decorative figures, sparklines or
hero metrics. The stats bar is drawn from the solved count over the team count.

## Key frames

Rendered at 1920x1080 and as a phone shows them (landscape full screen, portrait
inline). The renders live in the project files under `broadcast/design/`;
regenerate them with
`node docs/plans/broadcast-design/render.mjs --fonts <node_modules>`.

| Frame                                | Checks it carries                                                                                                                        |
| ------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `main`                               | 12 rows and 13 problems fit at 28 px; the longest team name truncates in the board, never in the ticker; first-solve marks; a medal line |
| `frozen`                             | pending cells, the 封榜 badge, the ticker without verdicts, the bar's freeze block                                                       |
| `focus`                              | a two-line team name, the card without the school (the name bar carries it), problem cells by letter, the last runs                      |
| `split`                              | name bars with the longest school names                                                                                                  |
| `stats`                              | 13 problems, an unsolved problem, a truncated first solver                                                                               |
| `lower-third`, `first-solve`, `hold` | the large sizes and the scrim                                                                                                            |

In portrait the inline player shows the frame at 390 px wide, where 28 px
becomes 5.7 CSS px: the board is for landscape and full screen, and the portrait
player shows the run of the show (the large sizes of cards and lower thirds)
legibly. That matches how viewers watch a stream they care about.

## Review checklist

Every overlay pull request is checked against this list, with renders at 1080p
and phone size in both languages and with the longest names in the roster:

1. Only tokens: no colour, size, duration or easing outside `tokens.css`.
2. No gradient, shadow, glow, blur, ring or rounded card; no glass or
   translucent panel but the full-screen scrim.
3. No text under 28 px; no `uppercase` or tracking; weights 400 and 600 only.
4. Motion is transform and opacity, one easing, no bounce, nothing looping.
5. Every number from the feed; nothing decorative.
6. Verdict colours used only for verdicts.
7. Long names truncate or use short names; nothing overflows the safe area.
8. It reads at phone size in landscape.

## Still to check

- The frames next to a real Bilibili player in the private test room (Phase 1
  rehearsal), and against the venue's real roster.
- The brand colour is a placeholder from Tsinghua purple until the organisers
  name THUPC's.
