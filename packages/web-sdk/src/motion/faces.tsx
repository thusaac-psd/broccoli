// What is on a screen never appears, changes or goes in one frame: a face
// that is replaced plays its way out as the new one plays its way in. The
// components set the classes; each screen's own CSS plays them:
//
//   .swap               the box both faces of a value share (laid out so
//                       they overlap: `display: inline-grid`, and each
//                       `.face` in `grid-area: 1 / 1`)
//   .face.in            a face coming in; `.in.first` came in with what
//                       brought it on screen and plays nothing of its own
//   .face.out           a face leaving, from where it shows: its way out
//                       starts at `--bc-from-opacity` and `--bc-from-y`
//
// A leaving face goes once its own way-out animation ends, so `.out` must
// play an animation.

import {
  type AnimationEvent,
  createContext,
  type CSSProperties,
  type ReactNode,
  use,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';

/** Whether the face around, or one around it, is still coming in: in its
    first render, or playing its way in. */
const Entering = createContext<(() => boolean) | null>(null);

/**
 * What `read` says of a face, asked once per task: reading a face's
 * animations makes the page work out its styles afresh, and every figure a
 * render mounts asks of the same faces around it, so a render that brings
 * in many rows asks once, not once per figure. The page does not change
 * within a render, so the answer holds until the task ends.
 */
let asked = new WeakMap<object, boolean>();
let forgetting = false;
function once(key: object, read: () => boolean): boolean {
  const known = asked.get(key);
  if (known !== undefined) return known;
  const value = read();
  asked.set(key, value);
  if (!forgetting) {
    forgetting = true;
    queueMicrotask(() => {
      asked = new WeakMap();
      forgetting = false;
    });
  }
  return value;
}

/** Whether nothing of the face around, or of one around it, is drawn yet:
    in its first render, or with its way in not yet started. */
const Unseen = createContext<(() => boolean) | null>(null);

/** Whether an element's way in has yet to start: it plays animations, and
    none of them has moved from its start. */
function drawnNone(el: HTMLElement): boolean {
  const playing = el
    .getAnimations()
    .filter((animation) => animation.playState !== 'finished');
  return (
    playing.length > 0 &&
    playing.every(
      (animation) =>
        (animation.effect?.getComputedTiming().progress ?? 0) === 0,
    )
  );
}

/** One face, telling what it holds whether it is still coming in. */
function Face({
  as: Tag,
  className,
  style,
  hidden,
  onAnimationEnd,
  holder,
  children,
}: {
  as: 'div' | 'span';
  className: string;
  style?: CSSProperties;
  hidden?: boolean;
  onAnimationEnd?: (event: AnimationEvent<HTMLElement>) => void;
  /** Kept pointing at the face's element. */
  holder?: { current: HTMLElement | null };
  children: ReactNode;
}) {
  const around = use(Entering);
  const aroundUnseen = use(Unseen);
  const element = useRef<HTMLElement | null>(null);
  const bind = useCallback(
    (el: HTMLElement | null) => {
      element.current = el;
      if (holder) holder.current = el;
    },
    [holder],
  );
  // Whether its own animation runs, as its animation events tell: known
  // without asking the page, which a render that mounts many figures under
  // it would otherwise do for each.
  const own = useRef<'unknown' | 'running' | 'done'>('unknown');
  const [entering] = useState(() => {
    const ask = (): boolean =>
      (around?.() ?? false) ||
      element.current === null ||
      own.current === 'running' ||
      (own.current === 'unknown' &&
        once(ask, () =>
          element
            .current!.getAnimations()
            .some((animation) => animation.playState !== 'finished'),
        ));
    return ask;
  });
  const [unseen] = useState(() => {
    const ask = (): boolean =>
      (aroundUnseen?.() ?? false) ||
      element.current === null ||
      once(ask, () => drawnNone(element.current!));
    return ask;
  });
  return (
    <Tag
      ref={bind as never}
      className={className}
      style={style}
      aria-hidden={hidden || undefined}
      onAnimationStart={(event) => {
        if (event.target === event.currentTarget) own.current = 'running';
      }}
      onAnimationEnd={(event) => {
        if (event.target === event.currentTarget) own.current = 'done';
        onAnimationEnd?.(event);
      }}
    >
      <Entering.Provider value={entering}>
        <Unseen.Provider value={unseen}>{children}</Unseen.Provider>
      </Entering.Provider>
    </Tag>
  );
}

/** A face that left: the last it showed, playing its way out. */
interface Leaving {
  id: string;
  node: ReactNode;
  style?: CSSProperties;
}

/** Where a face shows now, as its way out starts from: how drawn it is and
    how far it has risen, read off the page mid-animation. */
function shownFrom(el: HTMLElement | null): CSSProperties {
  if (!el) return {};
  const style = getComputedStyle(el);
  const rise =
    style.transform === 'none' ? 0 : new DOMMatrixReadOnly(style.transform).m42;
  return {
    '--bc-from-opacity': style.opacity,
    '--bc-from-y': `${rise}px`,
  } as CSSProperties;
}

/**
 * Something on air that is one thing at a time, `id` naming which: when it
 * changes, the face it showed stays in the page and plays its way out (the
 * `out` class) while the new one plays its way in (`in`), so nothing on air
 * appears, changes or goes in one frame. A leaving face goes once its own
 * way-out animation ends, on the animation's clock, never a timer's. `id`
 * null shows nothing, once the last face has left.
 */
export function Faces({
  id,
  children,
  className,
  as: Tag = 'div',
  style,
  from,
}: {
  id: string | null;
  children: ReactNode;
  className: string;
  as?: 'div' | 'span';
  style?: CSSProperties;
  /** The face drawn before this took over, already on air: what the first
      change plays out from. */
  from?: { id: string | null; node: ReactNode };
}) {
  const shown = useRef<{
    id: string | null;
    node: ReactNode;
    style?: CSSProperties;
  }>(from ? { ...from, style } : { id, node: children, style });
  const [leaving, setLeaving] = useState<Leaving[]>([]);
  const [showing, setShowing] = useState(from ? from.id : id);
  // The face showing now, read when it is replaced.
  const current = useRef<HTMLElement | null>(null);
  // The face it is drawn with comes in with whatever brings it on air (its
  // scene, a row coming into the window, a list opening), so it plays
  // nothing of its own (`first`); every change after plays its way in.
  const unseen = use(Unseen);
  const [first, setFirst] = useState(true);
  if (showing !== id) {
    // A change before anything of the face around is drawn is part of its
    // coming in: the new face takes the old one's place with it. Once the
    // face around shows at all, the change plays.
    const quiet = unseen?.() ?? false;
    if (first !== quiet) setFirst(quiet);
    // A change of face: the last one leaves in this same render, so no
    // frame shows neither. A face coming back while it leaves comes back
    // in, from where it is.
    const last = shown.current;
    const from = shownFrom(current.current);
    setShowing(id);
    setLeaving((faces) => [
      ...faces.filter((face) => face.id !== id && face.id !== last.id),
      ...(!quiet && last.id !== null && last.id !== id
        ? [{ id: last.id, node: last.node, style: { ...last.style, ...from } }]
        : []),
    ]);
  }
  useLayoutEffect(() => {
    shown.current = { id, node: children, style };
  });
  const gone = (face: Leaving) => (event: AnimationEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget) return;
    setLeaving((faces) => faces.filter((other) => other !== face));
  };
  // One keyed list, so a face that starts to leave keeps its element and
  // everything in it (its state, its sound) rather than starting again.
  const faces = leaving
    .filter((face) => face.id !== id)
    .map((face) => (
      <Face
        key={face.id}
        as={Tag}
        className={`${className} out`}
        style={face.style}
        hidden
        onAnimationEnd={gone(face)}
      >
        {face.node}
      </Face>
    ));
  if (id !== null) {
    faces.push(
      <Face
        key={id}
        as={Tag}
        className={`${className} in${first ? ' first' : ''}`}
        style={style}
        holder={current}
      >
        {children}
      </Face>,
    );
  }
  return <>{faces}</>;
}

/**
 * A value on air, text or a number, that never changes in one frame: the
 * old value plays its way out as the new one plays its way in, in the same
 * place (`.swap`, laid out so the two overlap).
 *
 * A value comes on air with whatever brings it (its scene, its row, its
 * list), and most never change while they show, so until its first change
 * it is drawn as the face it would show at rest and nothing more: a board
 * that brings in dozens of rows mounts their figures, not the parts that
 * play a change. The first change plays out from that face.
 */
export function Swap({
  value,
  className = '',
  render,
}: {
  value: string | number | null | undefined;
  className?: string;
  /** Draws the value, when it is more than its text. */
  render?: (text: string) => ReactNode;
}) {
  const text = value === null || value === undefined ? '' : String(value);
  const draw = (shown: string) => (render ? render(shown) : shown);
  const [first] = useState(text);
  const [changed, setChanged] = useState(false);
  if (!changed && text !== first) setChanged(true);
  return (
    <span className={`swap ${className}`.trim()}>
      {changed || text !== first ? (
        <Faces
          id={text === '' ? null : text}
          className="face"
          as="span"
          from={{ id: first === '' ? null : first, node: draw(first) }}
        >
          {draw(text)}
        </Faces>
      ) : text === '' ? null : (
        // The face `Faces` draws for a value it shows from the start.
        <span className="face in first">{draw(text)}</span>
      )}
    </span>
  );
}

/** An entry of a list on air, or one that left it and is playing its way
    out where it stood. */
export interface Kept<T> {
  item: T;
  key: string | number;
  /** It came into the list after the list's first showing: it plays its
      way in. */
  arrived: boolean;
  leaving: boolean;
  /** Called once its way out has played: it leaves the page. */
  gone: () => void;
}

interface Left<T> {
  item: T;
  key: string | number;
  /** The entry it followed when it left, or null at the top. */
  after: string | number | null;
}

/**
 * A list on air whose entries never vanish in one frame: one that leaves
 * the list stays where it stood, marked `leaving`, until its way out has
 * played and it calls `gone`. One that comes back while it leaves is the
 * list's again.
 */
export function useKept<T>(
  items: T[],
  keyOf: (item: T) => string | number,
): Kept<T>[] {
  const now = items.map((item) => ({ item, key: keyOf(item) }));
  const keys = new Set(now.map((entry) => entry.key));
  const last = useRef(now);
  // The entries of the list's first showing, there from the start; one
  // that leaves is no longer one of them.
  const first = useRef(new Set(keys));
  const [leaving, setLeaving] = useState<Left<T>[]>([]);
  // Entries gone from the list since the last render start leaving in this
  // same render, so no frame shows the list without them.
  const fresh: Left<T>[] = [];
  last.current.forEach((entry, i) => {
    if (keys.has(entry.key)) return;
    if (leaving.some((other) => other.key === entry.key)) return;
    fresh.push({ ...entry, after: i > 0 ? last.current[i - 1]!.key : null });
  });
  const back = leaving.some((entry) => keys.has(entry.key));
  if (fresh.length > 0 || back) {
    setLeaving((was) => [
      ...was.filter((entry) => !keys.has(entry.key)),
      ...fresh,
    ]);
  }
  useLayoutEffect(() => {
    last.current = now;
    for (const key of first.current) {
      if (!keys.has(key)) first.current.delete(key);
    }
  });
  const out: Kept<T>[] = now.map(({ item, key }) => ({
    item,
    key,
    arrived: !first.current.has(key),
    leaving: false,
    gone: () => {},
  }));
  for (const entry of [...leaving, ...fresh]) {
    if (out.some((other) => other.key === entry.key)) continue;
    const at =
      entry.after === null
        ? -1
        : out.findIndex((other) => other.key === entry.after);
    out.splice(at + 1, 0, {
      item: entry.item,
      key: entry.key,
      arrived: false,
      leaving: true,
      gone: () =>
        setLeaving((was) => was.filter((other) => other.key !== entry.key)),
    });
  }
  return out;
}
