import { useEffect, useState, useSyncExternalStore } from "react";
import { LandscapeMotion } from "./LandscapeMotion";

// Landscape themes play a looping video (public/scenery/video, sources in SOURCES.md). Phones on mobile data, data
// saver and reduced motion keep the light fallback instead: the still photo with the CSS effects of LandscapeMotion.
// The photo on body::before stays underneath, so nothing flashes while the video loads, and a failed video just
// leaves the fallback in place.

type Connection = EventTarget & { saveData?: boolean; type?: string };
const connection = () => (typeof navigator === "undefined" ? undefined : (navigator as Navigator & { connection?: Connection }).connection);

function videoAllowed() {
  const network = connection();
  if (network?.saveData || network?.type === "cellular") return false;
  return !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function subscribe(onChange: () => void) {
  const media = window.matchMedia("(prefers-reduced-motion: reduce)");
  media.addEventListener("change", onChange);
  connection()?.addEventListener("change", onChange);
  return () => { media.removeEventListener("change", onChange); connection()?.removeEventListener("change", onChange); };
}

export function SceneryBackdrop({ theme }: { theme: string }) {
  const allowed = useSyncExternalStore(subscribe, videoAllowed, () => false);
  const [failed, setFailed] = useState<string | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);
  const useVideo = allowed && failed !== theme;

  // A background tab or a hidden page should not keep decoding video.
  useEffect(() => {
    if (!useVideo) return;
    const sync = () => {
      const video = document.querySelector<HTMLVideoElement>(".scenery-video");
      if (!video) return;
      if (document.hidden) video.pause(); else void video.play().catch(() => undefined);
    };
    document.addEventListener("visibilitychange", sync);
    return () => document.removeEventListener("visibilitychange", sync);
  }, [useVideo]);

  return <>
    {playing !== theme && <LandscapeMotion theme={theme} />}
    {useVideo && <video key={theme} className="scenery-video" data-playing={playing === theme || undefined} aria-hidden="true"
      src={`/scenery/video/${theme}.mp4`} autoPlay muted loop playsInline disablePictureInPicture preload="auto"
      onPlaying={() => setPlaying(theme)} onError={() => { setFailed(theme); setPlaying(null); }} />}
  </>;
}
