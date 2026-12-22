import {
  appendFileSync,
  existsSync,
  mkdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type { Page } from '../api';

// The frame checker's capture. The page's animation clock is held still and
// every animation is stepped a sixtieth of a second at a time, the page's
// timers with it, and a frame is shot at each step, with what the page says
// of its moving parts. `scripts/frame-check` reads the reels it writes.

/** Where reels are written: outside the repository, as nothing of a reel is
    kept in it. */
export const FRAMES_DIR = process.env.FRAMES_DIR ?? join(tmpdir(), 'frames');

/** The frames a second every reel is stepped at. */
export const FRAME_RATE = 60;
const FRAME_MS = 1000 / FRAME_RATE;

/**
 * Where the parts the DOM rule follows are, as selectors. Everything is
 * looked for inside `screen`, what goes on air.
 */
export interface Marks {
  screen: string;
  /** The board's sheet: every row on it, moving under its window, the
      sheet's parent element. Several are tried in turn: while one board
      dissolves into another, the one coming in. */
  sheet?: string | string[];
  /** A row of the sheet. */
  row?: string;
  /** The class a flying row has: it moves on screen, the sheet under it. */
  flying?: string;
  /** The class a row lifted over the rows it passes has. */
  lifted?: string;
  /** A row's name, which says which row it is in `places.tsv`. */
  name?: string;
  /** A row's cells, whose colour is followed with its text. */
  cell?: string;
  /** Lists and layers that play a flourish as a whole. */
  flourishes?: Flourish[];
  /** Parts drawn over the board that move from place to place (a band
      marking a row): each moves no further a frame than the sheet may, and
      fades in and out. */
  overlays?: string;
  /** Particles (confetti) whose many small pieces tumble as they fall:
      left to the eye, and neither rule judges them. */
  particles?: string;
}

/**
 * A group that plays a flourish (a list opening a row, a card coming in
 * over its scrim, a panel opening in place): followed each frame, its
 * parts' boxes and opacity, and while one of `animations` or
 * `transitions` runs on it or inside it, that driver's timing.
 */
export interface Flourish {
  group: string;
  /** `award` is shown over the screen: it must not come in at once.
      `reveal` opens in place: judged by its height. */
  kind: 'list' | 'award' | 'reveal';
  /** Its moving parts, inside it; `:scope` is the group itself. */
  parts: string;
  animations?: string[];
  /** Animations that drive it only when they play on the group itself. */
  ownAnimations?: string[];
  transitions?: string[];
}

/**
 * What the checker holds the motion to, written with the reel: a row's
 * height, the most the sheet carries in a frame, and the step a row takes
 * aside as another passes.
 */
export interface Limits {
  rowPx: number;
  maxFramePx: number;
  stepMs: number;
  stepEase: [number, number, number, number];
  /** A Swap's face: its rise in ems, its time and its easing. */
  swapRiseEm: number;
  swapMs: number;
  swapEase: [number, number, number, number];
}

/**
 * Holds the page's animations still, to be stepped by `step`. With
 * `timers`, the page's own clock too: the test installed Playwright's clock
 * before the page loaded, and each step runs its timers a frame on.
 */
export async function freeze(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Animation.enable');
  await cdp.send('Animation.setPlaybackRate', { playbackRate: 0 });
}

/** Advances every animation a frame, and with `timers` the page's clock;
    finished ones are finished so their events fire. Returns how many are
    still under way. */
export async function step(page: Page, timers = false): Promise<number> {
  if (timers) await page.clock.runFor(FRAME_MS);
  return page.evaluate(async (frameMs) => {
    // What a timer that just ran changed is committed before the frame.
    await new Promise<void>((resolve) => {
      const channel = new MessageChannel();
      channel.port1.onmessage = () => resolve();
      channel.port2.postMessage(null);
    });
    let live = 0;
    // An animation this clock finished stays finished, as a browser running
    // in real time keeps it when its timing changes later (a delay set on a
    // finished face moves it to its new end). Held at a playback rate of 0,
    // the browser would run it again from its old end instead.
    const w = window as unknown as { __framesDone?: WeakSet<Animation> };
    w.__framesDone ??= new WeakSet();
    for (const a of document.getAnimations()) {
      if (w.__framesDone.has(a)) {
        if (a.playState !== 'finished') a.finish();
        continue;
      }
      if (a.playState === 'finished') continue;
      const timing = a.effect?.getComputedTiming();
      const end = Number(timing?.endTime ?? 0);
      if (!Number.isFinite(end)) {
        // One the page holds (`animation-play-state: paused`) stays put.
        if (a.playState === 'paused') continue;
        a.currentTime = Number(a.currentTime ?? 0) + frameMs;
        continue;
      }
      const next = Number(a.currentTime ?? 0) + frameMs;
      if (next >= end - 0.5) {
        a.finish();
        w.__framesDone.add(a);
      } else {
        a.currentTime = next;
        live++;
      }
    }
    return live;
  }, FRAME_MS);
}

/** Every row's box against where its moves put it on the sheet: the
    transform and translate it has, with nothing else (a scale, a margin, a
    layout shift) carrying it off. Returns the worst, in px. */
function placed(page: Page, marks: Marks) {
  return page.evaluate((marks) => {
    if (!marks.sheet || !marks.row) return null;
    const screen = document.querySelector(marks.screen);
    let sheet: Element | null = null;
    for (const selector of [marks.sheet].flat()) {
      sheet ??= screen?.querySelector(selector) ?? null;
    }
    if (!sheet) return null;
    const flying = marks.flying ?? '.flying';
    const top = sheet.getBoundingClientRect().top;
    let worst = { off: 0, name: '', flying: false };
    const tops: Record<string, number> = {};
    for (const row of Array.from(
      sheet.querySelectorAll<HTMLElement>(marks.row),
    )) {
      const style = getComputedStyle(row);
      const moved =
        style.transform === 'none'
          ? 0
          : new DOMMatrixReadOnly(style.transform).m42;
      const held =
        style.translate === 'none'
          ? 0
          : parseFloat(style.translate.split(' ')[1] ?? '0');
      const box = row.getBoundingClientRect();
      const off =
        box.top +
        box.height / 2 -
        top -
        (row.offsetTop + moved + held + row.offsetHeight / 2);
      const name = marks.name
        ? (row.querySelector(marks.name)?.textContent ?? '')
        : '';
      const flies = row.matches(flying);
      if (!flies) tops[name] = box.top - top;
      if (Math.abs(off) > Math.abs(worst.off)) {
        worst = { off, name, flying: flies };
      }
    }
    return { ...worst, tops };
  }, marks);
}

/** The parts the DOM rule follows, in one frame. */
function domFrame(page: Page, marks: Marks) {
  return page.evaluate((marks) => {
    const w = window as unknown as {
      __framesIds?: WeakMap<Element, number>;
      __framesNext?: number;
      __framesRunning?: Set<Element>;
    };
    w.__framesIds ??= new WeakMap();
    w.__framesNext ??= 1;
    w.__framesRunning ??= new Set();
    const idOf = (el: Element) => {
      let id = w.__framesIds!.get(el);
      if (!id) {
        id = w.__framesNext!++;
        w.__framesIds!.set(el, id);
      }
      return id;
    };
    const screen = document.querySelector(marks.screen);
    const inScreen = (el: Element | null) => !!el && !!screen?.contains(el);
    const opacityOf = (el: Element | null) => {
      let o = 1;
      for (let e = el; e && e !== screen?.parentElement; e = e.parentElement) {
        const st = getComputedStyle(e);
        if (st.visibility === 'hidden' || st.display === 'none') return 0;
        o *= Number(st.opacity);
      }
      return o;
    };
    // How much of a part an inset clip leaves showing: a card wiped in
    // shows as it opens, though its opacity is whole throughout.
    const shownOf = (el: Element) => {
      const m = /^inset\(([^)]*)\)/.exec(getComputedStyle(el).clipPath);
      if (!m) return 1;
      const b = el.getBoundingClientRect();
      const [t, r = t, bo = t, l = r] = m[1]
        .split(/\s+round\s+/)[0]
        .trim()
        .split(/\s+/);
      const px = (v: string, of: number) =>
        v.endsWith('%') ? (parseFloat(v) / 100) * of : parseFloat(v) || 0;
      const w = Math.max(0, b.width - px(l, b.width) - px(r, b.width));
      const h = Math.max(0, b.height - px(t, b.height) - px(bo, b.height));
      return b.width && b.height ? (w * h) / (b.width * b.height) : 1;
    };
    const box = (el: Element) => {
      const b = el.getBoundingClientRect();
      return { left: b.left, top: b.top, right: b.right, bottom: b.bottom };
    };
    const reachOf = (shadow: string) => {
      let reach = 0;
      if (!shadow || shadow === 'none') return 0;
      for (const part of shadow.split(/,(?![^(]*\))/)) {
        if (/\binset\b/.test(part)) continue;
        const px = (part.match(/-?[\d.]+px/g) ?? []).map(parseFloat);
        const [x = 0, y = 0, blur = 0, spread = 0] = px;
        reach = Math.max(
          reach,
          Math.abs(x) + blur + spread,
          Math.abs(y) + blur + spread,
        );
      }
      return reach;
    };

    // Every Swap while a face of it runs, followed to the frame it stops or
    // leaves the page: each face's box, opacity, rise and timing.
    const ownText = (face: Element) => {
      let text = '';
      const walk = document.createTreeWalker(face, NodeFilter.SHOW_TEXT);
      for (let n = walk.nextNode(); n; n = walk.nextNode()) {
        if (n.parentElement?.closest('.swap') === face.parentElement) {
          text += n.textContent ?? '';
        }
      }
      return text.trim();
    };
    const swaps = [];
    const gone = [];
    for (const swap of Array.from(w.__framesRunning)) {
      if (!swap.isConnected) {
        gone.push(idOf(swap));
        w.__framesRunning.delete(swap);
      }
    }
    for (const swap of Array.from(screen?.querySelectorAll('.swap') ?? [])) {
      const faces = Array.from(swap.children).filter((f) =>
        f.classList.contains('face'),
      );
      const running = faces.some((f) =>
        f
          .getAnimations()
          .some((a) => a.playState === 'running' || a.playState === 'paused'),
      );
      if (!running && !w.__framesRunning.has(swap)) continue;
      if (running) w.__framesRunning.add(swap);
      else w.__framesRunning.delete(swap);
      swaps.push({
        id: idOf(swap),
        running,
        faces: faces.map((f) => {
          const st = getComputedStyle(f);
          const t = f.getAnimations()[0]?.effect?.getComputedTiming();
          return {
            id: idOf(f),
            cls: f.classList.contains('in')
              ? 'in'
              : f.classList.contains('out')
                ? 'out'
                : '',
            ...box(f),
            // Its own: a board or scene fading round it is judged as that
            // group's fade, not as the face's.
            o: Number(st.opacity),
            ty:
              st.transform === 'none'
                ? 0
                : new DOMMatrixReadOnly(st.transform).m42,
            // Its own text: a swap inside it plays its own faces, judged
            // as that swap's.
            text: ownText(f),
            em: parseFloat(st.fontSize),
            ms: Number(t?.duration ?? 0),
          };
        }),
      });
    }

    // Every colour in a transition: the strip that colour paints.
    // Every length in a transition (a border's width, a padding): its
    // value each frame and the span it plays over. A width draws in whole
    // pixels, so one can step where its colour beside it eases.
    const lengths = [];
    const sized = new Set<Element>();
    for (const a of document.getAnimations()) {
      // A grid's tracks are judged as the reveal they play.
      if (
        !(a instanceof CSSTransition) ||
        /color|^grid-/.test(a.transitionProperty)
      ) {
        continue;
      }
      const el = (a.effect as KeyframeEffect).target as Element | null;
      if (!el || !inScreen(el)) continue;
      const prop = a.transitionProperty;
      const ends = (a.effect as KeyframeEffect)
        .getKeyframes()
        .map((k) =>
          String(
            k[prop.replace(/-(.)/g, (_, c: string) => c.toUpperCase())] ?? '',
          ),
        );
      const value = getComputedStyle(el).getPropertyValue(prop);
      if (![value, ...ends].every((v) => /^-?[\d.]+px$/.test(v))) continue;
      sized.add(el);
      lengths.push({
        id: idOf(el),
        prop,
        ...box(el),
        value: parseFloat(value),
        from: parseFloat(ends[0]!),
        to: parseFloat(ends[ends.length - 1]!),
      });
    }
    const accents = [];
    for (const a of document.getAnimations()) {
      if (
        !(a instanceof CSSTransition) ||
        !/color/.test(a.transitionProperty)
      ) {
        continue;
      }
      const el = (a.effect as KeyframeEffect).target as Element | null;
      if (!el || !inScreen(el)) continue;
      const st = getComputedStyle(el);
      const b = el.getBoundingClientRect();
      const prop = a.transitionProperty;
      const side = prop.match(/^border-(left|right|top|bottom)-color$/)?.[1];
      let strip = {
        left: b.left,
        top: b.top,
        right: b.right,
        bottom: b.bottom,
      };
      if (side === 'left') {
        strip = { ...strip, right: b.left + parseFloat(st.borderLeftWidth) };
      } else if (side === 'right') {
        strip = { ...strip, left: b.right - parseFloat(st.borderRightWidth) };
      } else if (side === 'top') {
        strip = { ...strip, bottom: b.top + parseFloat(st.borderTopWidth) };
      } else if (side === 'bottom') {
        strip = { ...strip, top: b.bottom - parseFloat(st.borderBottomWidth) };
      } else if (prop !== 'background-color' || (el.textContent ?? '').trim()) {
        continue;
      }
      accents.push({
        id: idOf(el),
        prop,
        ...strip,
        value: st.getPropertyValue(prop),
        // Its box also changes size or weight: the pixels there are judged
        // as they are, not left to the colour's own rule.
        mixed: sized.has(el),
      });
    }

    // Flourishes: each group on air every frame, so one that happens in a
    // single frame is seen against the frame before it; while its driver
    // runs, the driver's timing.
    const flourishes = [];
    for (const f of marks.flourishes ?? []) {
      for (const group of Array.from(screen?.querySelectorAll(f.group) ?? [])) {
        let driver: {
          name: string;
          ms: number;
          easing: string;
          seg: number;
        } | null = null;
        const all = [group, ...Array.from(group.querySelectorAll('*'))];
        for (const el of all) {
          for (const a of el.getAnimations()) {
            if (!(a.playState === 'running' || a.playState === 'paused')) {
              continue;
            }
            if ((a.effect as KeyframeEffect).target !== el) continue;
            let name: string;
            let easing: string;
            if (a instanceof CSSAnimation) {
              name = a.animationName;
              const own = (f.ownAnimations ?? []).includes(name);
              if (!(f.animations ?? []).includes(name) && !own) continue;
              if (own && el !== group) continue;
              easing = getComputedStyle(el).animationTimingFunction;
            } else if (a instanceof CSSTransition) {
              name = a.transitionProperty;
              if (!(f.transitions ?? []).includes(name)) continue;
              easing = getComputedStyle(el).transitionTimingFunction;
            } else {
              continue;
            }
            const offsets = (a.effect as KeyframeEffect)
              .getKeyframes()
              .map((k) => Number(k.computedOffset));
            let seg = 1;
            for (let i = 1; i < offsets.length; i++) {
              if (offsets[i]! - offsets[i - 1]! > 0.001) {
                seg = Math.min(seg, offsets[i]! - offsets[i - 1]!);
              }
            }
            const t = (a.effect as KeyframeEffect).getComputedTiming();
            const d = {
              name,
              ms: Number(t.duration ?? 0),
              easing: easing.split(/,(?![^(]*\))/)[0]!.trim(),
              seg,
            };
            if (!driver || d.ms * d.seg < driver.ms * driver.seg) driver = d;
          }
        }
        const parts = Array.from(group.querySelectorAll(f.parts));
        if (group.matches(f.parts)) parts.unshift(group);
        flourishes.push({
          id: idOf(group),
          kind: f.kind,
          running: driver !== null,
          // How much of it shows, its scene's fade and every layer over it.
          seen: opacityOf(group),
          driver,
          ...box(group),
          parts: parts.map((el) => ({
            id: idOf(el),
            ...box(el),
            o: Number(getComputedStyle(el).opacity) * shownOf(el),
          })),
        });
      }
    }

    let sheet: Element | null = null;
    for (const selector of [marks.sheet ?? []].flat()) {
      sheet ??= screen?.querySelector(selector) ?? null;
    }
    // Parts over the board that move from place to place, against the
    // sheet when they ride on it.
    const sheetTop = sheet?.getBoundingClientRect().top ?? 0;
    const overlays = Array.from(
      marks.overlays ? (screen?.querySelectorAll(marks.overlays) ?? []) : [],
    ).map((el) => {
      const b = box(el);
      const on = !!sheet?.contains(el);
      return {
        id: idOf(el),
        onSheet: on,
        ...b,
        rel: on ? b.top - sheetTop : b.top,
        o: opacityOf(el),
      };
    });
    const particles = Array.from(
      marks.particles ? (screen?.querySelectorAll(marks.particles) ?? []) : [],
    )
      .map((el) => box(el))
      .filter((b) => b.right > b.left && b.bottom > b.top);
    const win = sheet?.parentElement;
    if (!sheet || !win || !marks.row) {
      return {
        swaps,
        gone,
        accents,
        lengths,
        flourishes,
        overlays,
        particles,
      };
    }
    const w0 = win.getBoundingClientRect();
    const rowEls = Array.from(sheet.querySelectorAll<HTMLElement>(marks.row));
    const ROW = rowEls[0]?.offsetHeight ?? 64;
    // A band one row high at each edge of the window the rows slide under.
    const bands: {
      kind: string;
      left: number;
      right: number;
      top: number;
      bottom: number;
      reach: number;
    }[] = [
      {
        kind: 'top',
        left: w0.left,
        right: w0.right,
        top: w0.top,
        bottom: w0.top + ROW,
        reach: 0,
      },
      {
        kind: 'bottom',
        left: w0.left,
        right: w0.right,
        top: w0.bottom - ROW,
        bottom: w0.bottom,
        reach: 0,
      },
    ];
    const flying = marks.flying ?? '.flying';
    const lifted = marks.lifted ?? '.lifted';
    // The flier and every row lifted with it: each glows over the rows it
    // passes.
    for (const up of rowEls.filter(
      (row) => row.matches(flying) || row.matches(lifted),
    )) {
      const reach = reachOf(getComputedStyle(up).boxShadow);
      const f = up.getBoundingClientRect();
      bands.push({
        kind: 'flier',
        left: f.left - reach,
        right: f.right + reach,
        top: f.top - reach,
        bottom: f.bottom + reach,
        reach,
      });
    }
    const rows = [];
    for (const row of rowEls) {
      const b = row.getBoundingClientRect();
      if (b.height === 0) continue;
      const inBand = bands.some(
        (band) => !(b.bottom < band.top || b.top > band.bottom),
      );
      // How much of the row the window shows.
      const shown = Math.max(
        0,
        Math.min(b.bottom, w0.bottom) - Math.max(b.top, w0.top),
      );
      const leaves = [];
      for (const el of inBand ? Array.from(row.querySelectorAll('*')) : []) {
        const own = Array.from(el.childNodes)
          .filter((n) => n.nodeType === 3)
          .map((n) => n.textContent)
          .join('')
          .trim();
        const cell = marks.cell ? el.matches(marks.cell) : false;
        if (!own && !cell) continue;
        leaves.push({
          id: idOf(el),
          text: own,
          o: opacityOf(el),
          bg: cell ? getComputedStyle(el).backgroundColor : '',
        });
      }
      // How far its glow, if it has one, reaches into the window.
      const reach = reachOf(getComputedStyle(row).boxShadow);
      const glow = reach
        ? Math.max(
            0,
            Math.min(b.bottom + reach, w0.bottom) -
              Math.max(b.top - reach, w0.top),
          ) - shown
        : 0;
      rows.push({
        id: idOf(row),
        flying: row.matches(flying),
        inBand,
        shown,
        glow,
        top: b.top,
        height: b.height,
        o: inBand ? opacityOf(row) : null,
        leaves,
      });
    }
    return {
      // Which sheet: a cut changes it, and rows on two sheets are not one.
      sheet: idOf(sheet),
      sheetTop: sheet.getBoundingClientRect().top,
      bands,
      rows,
      swaps,
      gone,
      accents,
      lengths,
      flourishes,
      overlays,
      particles,
    };
  }, marks);
}

/**
 * One reel: a frame shot at every step, with what the page says of its
 * moving parts (`dom.jsonl`), every row against its place (`places.tsv`),
 * the moments the test marks (`marks.tsv`) and the limits it is held to
 * (`meta.json`).
 */
export class Reel {
  readonly dir: string;
  n = 0;
  private marks: string[] = [];
  private places: string[] = [];
  private lastTops: Record<string, number> | null = null;
  private readonly page: Page;
  readonly name: string;
  private readonly on: Marks;
  /** Whether the page's own clock is stepped with its animations. */
  private readonly timers: boolean;
  constructor(
    page: Page,
    name: string,
    on: Marks,
    limits: Limits,
    timers = false,
  ) {
    this.page = page;
    this.name = name;
    this.on = on;
    this.timers = timers;
    this.dir = join(FRAMES_DIR, name);
    if (existsSync(this.dir)) rmSync(this.dir, { recursive: true });
    mkdirSync(this.dir, { recursive: true });
    writeFileSync(
      join(this.dir, 'meta.json'),
      JSON.stringify(
        { name, frameRate: FRAME_RATE, marks: on, limits },
        null,
        2,
      ),
    );
  }
  async shoot() {
    const dom = await domFrame(this.page, this.on);
    appendFileSync(
      join(this.dir, 'dom.jsonl'),
      JSON.stringify({ n: this.n, ...dom }) + '\n',
    );
    const worst = await placed(this.page, this.on);
    if (worst) {
      // The fastest any row but the flier moved on the sheet since the
      // last frame.
      let fastest = 0;
      let who = '';
      for (const [name, y] of Object.entries(worst.tops)) {
        const was = this.lastTops?.[name];
        if (was !== undefined && Math.abs(y - was) > Math.abs(fastest)) {
          fastest = y - was;
          who = name;
        }
      }
      this.lastTops = worst.tops;
      this.places.push(
        `${this.n}\t${worst.off.toFixed(2)}\t${worst.flying ? 'flying' : ''}\t${worst.name}\t${fastest.toFixed(1)}\t${who}`,
      );
      writeFileSync(
        join(this.dir, 'places.tsv'),
        this.places.join('\n') + '\n',
      );
    }
    await this.page.screenshot({
      path: join(this.dir, `f${String(this.n++).padStart(5, '0')}.png`),
    });
  }
  /** Names the moment the next frame shows. */
  mark(label: string) {
    this.marks.push(`${this.n}\t${label}`);
    writeFileSync(join(this.dir, 'marks.tsv'), this.marks.join('\n') + '\n');
  }
  /** Steps and shoots `frames` frames. */
  async run(frames: number) {
    for (let i = 0; i < frames; i++) {
      await step(this.page, this.timers);
      await this.shoot();
    }
  }
  /** Steps and shoots until `done` holds and nothing animates, then a few
      still frames. */
  async until(done: () => Promise<boolean> = async () => true, max = 900) {
    let still = 0;
    for (let i = 0; i < max && still < 8; i++) {
      const live = await step(this.page, this.timers);
      await this.shoot();
      still = live === 0 && (await done()) ? still + 1 : 0;
    }
  }
}
