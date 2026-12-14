import { useEffect, useRef, useState } from 'react';

import {
  OBS_ADDRESS,
  type ObsEvent,
  type ObsLink,
  ObsSocket,
  type Socket,
} from './obs-socket.ts';
import {
  type StreamHealth,
  type StreamStatus,
  StreamWatch,
} from './stream-health.ts';

/** How often the stream's status is read. */
const STREAM_EVERY_MS = 2_000;

export interface Obs {
  link: ObsLink;
  /** The scenes, top first as OBS lists them; empty until read. */
  scenes: string[];
  /** The scene on air in OBS. */
  program: string | null;
  stream: StreamHealth | null;
  /** The open connection, for requests; null while there is none. */
  socket: ObsSocket | null;
}

const openSocket = (address: string) =>
  new WebSocket(address) as unknown as Socket;

/**
 * A connection to the OBS the dock runs in, signed in with `password`
 * (`null` while none is known), with its scenes, the scene on air and the
 * stream's health kept current.
 */
export function useObs(password: string | null): Obs {
  const [link, setLink] = useState<ObsLink>('connecting');
  const [scenes, setScenes] = useState<string[]>([]);
  const [program, setProgram] = useState<string | null>(null);
  const [stream, setStream] = useState<StreamHealth | null>(null);
  const [socket, setSocket] = useState<ObsSocket | null>(null);
  const watch = useRef(new StreamWatch());

  useEffect(() => {
    if (password === null) return;
    let live = true;
    const readScenes = async (obs: ObsSocket) => {
      const list = await obs.request<{
        currentProgramSceneName: string;
        scenes: { sceneName: string; sceneIndex: number }[];
      }>('GetSceneList');
      if (!live) return;
      // OBS numbers scenes from the bottom of its list.
      setScenes(
        [...list.scenes]
          .sort((a, b) => b.sceneIndex - a.sceneIndex)
          .map((scene) => scene.sceneName),
      );
      setProgram(list.currentProgramSceneName);
    };
    const onEvent = (event: ObsEvent) => {
      const data = event.eventData ?? {};
      if (event.eventType === 'CurrentProgramSceneChanged') {
        setProgram(String(data.sceneName));
      } else if (
        event.eventType === 'SceneListChanged' ||
        event.eventType === 'SceneNameChanged' ||
        event.eventType === 'SceneCreated' ||
        event.eventType === 'SceneRemoved'
      ) {
        void readScenes(obs).catch(() => {});
      }
    };
    const obs = new ObsSocket({
      address: OBS_ADDRESS,
      password,
      open: openSocket,
      onLink: (next) => {
        if (!live) return;
        setLink(next);
        if (next === 'connected') {
          setSocket(obs);
          void readScenes(obs).catch(() => {});
        } else {
          setSocket(null);
          setStream(null);
        }
      },
      onEvent,
    });
    obs.start();
    const timer = window.setInterval(() => {
      if (!obs.connected) return;
      // Timed when asked: OBS answers in its own time, the counters are
      // as of the request.
      const at = performance.now();
      obs
        .request<StreamStatus>('GetStreamStatus')
        .then((status) => {
          if (live) setStream(watch.current.read(status, at));
        })
        .catch(() => {});
    }, STREAM_EVERY_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
      obs.stop();
      setSocket(null);
    };
  }, [password]);

  return { link, scenes, program, stream, socket };
}
