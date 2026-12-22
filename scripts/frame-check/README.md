# Frame checker

Judges whether anything on air changes in one frame: a row that jumps, a figure
that snaps, a card that pops in. A browser run shoots a reel, a frame every
sixtieth of a second with what the page says of its moving parts, and these
scripts judge it by two rules.

- The pixel rule (`pixel.py`) looks at the frames. It cuts each frame into 8 by
  8 tiles and flags a tile that changes in one frame and then holds, unless the
  change is explained: the tile shifted, the sheet under it carried it, a moving
  edge swept it, or the DOM rule judges that part.
- The DOM rule (`dom.py`) looks at the parts. A row moves no further a frame
  than the limits the reel was shot with allow, a figure swaps by its faces, a
  card or list comes in by its flourish, an overlay glides, and nothing appears
  or leaves showing. A colour in a transition moves a little each frame, and a
  length in one (a ring's weight, a padding) steps less than a pixel, or a
  quarter of its span, a frame: a border width draws in whole pixels. A box
  whose colour and size change together is left to the pixel rule as well.

## Shooting a reel

Reels are shot by Playwright files named `*.frames.ts`, under `packages/web/e2e`
or a plugin's `frontend/e2e`, with the capture in
`packages/web/e2e/frames/capture.ts`. They use the built app, so build it first
(`pnpm build`, see the `broccoli-web-screenshots` skill).

```bash
pnpm --filter @broccoli/web frames resolver.frames          # every reel in that file
pnpm --filter @broccoli/web frames resolver.frames -g climb # one test
```

Reels go to `$FRAMES_DIR` (a `frames` folder in the system temp folder by
default), one folder per reel: `fNNNNN.png`, `dom.jsonl`, `places.tsv`,
`marks.tsv` and `meta.json`. A reel of a few hundred frames takes minutes.

## Judging it

```bash
python3 scripts/frame-check/frame_check.py check $FRAMES_DIR/resolver-climbs
python3 scripts/frame-check/frame_check.py controls $FRAMES_DIR/control-*
python3 scripts/frame-check/frame_check.py video $FRAMES_DIR/resolver-climbs out.mp4
```

`check` writes `report.txt` into the reel and exits 1 on any finding. Each pixel
finding names its frame, the mark before it and the box of tiles; look at the
frames around it before deciding. A text edge settling by one pixel where a
composited move ends shows here too.

`controls` runs the seeded controls: reels the same scene shot with the motion
broken on purpose (`control-<scene>-flight`, `control-<scene>-figures`) must be
caught, and the same scene shot through the control's path unbroken
(`control-<scene>-eased`) must be clean. A change to either rule keeps them that
way.

`video` encodes the reel at 60 fps and checks the video against the reel frame
by frame, so the video shows what was judged.

Needs Python 3 with NumPy and Pillow, and ffmpeg for `video`.

## Keep reports out of the repository

Reels, reports, crops and videos stay in `$FRAMES_DIR` or wherever the review
keeps them; nothing the checker writes is committed.
