import { useEffect, useState } from 'react';

/** The faces and weights a screen draws with (`fonts.css`, which names
    them apart from the system faces the app lists). */
const FACES = [
  '400 32px "Studio Barlow Condensed"',
  '600 32px "Studio Barlow Condensed"',
  '400 32px "Studio Noto Sans SC"',
  '600 32px "Studio Noto Sans SC"',
];
/** How long a screen waits for its faces before it draws anyway. */
const FONT_WAIT_MS = 10_000;

/**
 * Whether the screen's faces are in, so it draws once in its own faces
 * instead of swapping them on air. Gives up after `FONT_WAIT_MS` and draws
 * in the fallback face: a screen that never draws is worse.
 */
export function useFontsReady(): boolean {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    let done = false;
    const finish = () => {
      if (!done) {
        done = true;
        setReady(true);
      }
    };
    const timer = setTimeout(finish, FONT_WAIT_MS);
    // The Han face loads only the ranges its sample text needs.
    void Promise.allSettled(
      FACES.map((face) => document.fonts.load(face, 'A1 比赛')),
    ).then(finish);
    return () => {
      done = true;
      clearTimeout(timer);
    };
  }, []);
  return ready;
}
