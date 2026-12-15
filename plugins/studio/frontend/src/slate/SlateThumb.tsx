import { useRef } from 'react';

import { useFrameScale } from '../monitor.ts';
import type { Slate } from './model.ts';
import { SlateCanvas, type SlateData } from './SlateCanvas.tsx';
import { SlateScene, type SlateSource } from './SlateScene.tsx';

/**
 * Slate `id` at `version`, drawn whole and scaled to the width it is given:
 * the picture a director picks a slate by. With `draft`, that slate is drawn
 * as it is being edited instead.
 */
export function SlateThumb({
  id,
  version,
  source,
  data,
  draft,
}: {
  id: number;
  version: number;
  source: SlateSource;
  data: SlateData;
  draft?: Slate;
}) {
  const box = useRef<HTMLDivElement>(null);
  const scale = useFrameScale(box);
  return (
    <div ref={box} className="bc-monitor" aria-hidden>
      {scale > 0 ? (
        <div
          className="bc-monitor-frame"
          style={{ transform: `scale(${scale})` }}
        >
          <div className="bc-screen">
            {draft ? (
              <SlateCanvas
                slate={draft}
                artwork={source.artwork}
                {...data}
                kit={source.kit}
              />
            ) : (
              <SlateScene
                id={id}
                version={version}
                source={source}
                data={data}
                fallback={null}
              />
            )}
          </div>
        </div>
      ) : null}
    </div>
  );
}
