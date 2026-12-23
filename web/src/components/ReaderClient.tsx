"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createBookmark, deleteBookmark, getBook, getBookmarks, getChapter, getProgress, saveProgress, TtsChunk, type ReadingProgress } from "../lib/api";
import { Icon } from "./Icon";
import { AtmosphereControls } from "./ReadingAtmosphere";
import { CultivationMoments } from "./CultivationMoments";
import { momentKind } from "../lib/cultivation-moments";
import { weatherMatches, type WeatherMatch } from "../lib/weather-words";
import { TtsPlayer } from "./TtsPlayer";
import { readingFonts, readingFontFamily, type ReadingFont } from "../lib/reading-fonts";
import { useReadingFont } from "../lib/use-reading-font";
import { matchingPreset, readingTemplates, typographyPresets } from "../lib/reading-presets";
import { defaultPreferences, readingThemes, themeSwatchStyle, useReadingPreferences, useReaderSession, type FollowFx } from "../lib/reading-preferences";
import { characterRange, scrollToCharacter, visibleCharacter } from "../lib/reader-position";
import { useTtsSession } from "../lib/tts-session";
import { audioPosition, revealStop } from "../lib/tts-progress";

// Weather words become one span per letter so CSS can run them in sequence; the characters (and UTF-16 offsets) are unchanged.
function runText(text: string, from: number, to: number, matches: WeatherMatch[]): ReactNode[] {
  const nodes: ReactNode[] = [];
  let cursor = from;
  for (const match of matches) {
    if (match.end <= cursor || match.start >= to) continue;
    const start = Math.max(cursor, match.start), end = Math.min(to, match.end);
    if (start > cursor) nodes.push(text.slice(cursor, start));
    // A bare space inside an inline-block would collapse, gluing "mặt trời" together.
    nodes.push(<span className={`wx wx-${match.kind}`} key={start}>{Array.from(text.slice(start, end), (letter, i) => letter === " " ? " " : <i key={i} style={{ "--i": start - match.start + i } as CSSProperties}>{letter}</i>)}</span>);
    cursor = end;
  }
  if (cursor < to) nodes.push(text.slice(cursor, to));
  return nodes;
}

// Per-letter spans (capped delay) so a long sentence does not wait seconds for its last letters.
const letters = (text: string, from: number, to: number) => Array.from(text.slice(from, to), (letter, i) => /\s/.test(letter) ? letter : <i key={i} style={{ "--i": Math.min(i, 30) } as CSSProperties}>{letter}</i>);

function highlightedText(text: string, chunks: TtsChunk[], activeChunk: number | null, reveal: number, from: number, fx: FollowFx, matches: WeatherMatch[]): ReactNode[] {
  const nodes: ReactNode[] = [];
  let cursor = 0;
  chunks.forEach((chunk) => {
    const start = Math.max(cursor, chunk.startCharacter);
    const end = Math.min(text.length, chunk.endCharacter);
    if (start > cursor) nodes.push(<span key={`text-${cursor}`}>{runText(text, cursor, start, matches)}</span>);
    if (end > start) {
      const isActive = activeChunk === chunk.chunkIndex;
      const split = isActive ? Math.max(start, Math.min(end, reveal)) : end;
      // The text revealed since the last tick carries the chosen effect; keying it by `split` replays the effect for each new word.
      const recentStart = fx !== "none" && isActive ? Math.max(start, Math.min(split, from)) : split;
      nodes.push(<mark className={isActive ? "reading-highlight scroll-mt-28" : "rounded bg-transparent text-inherit"} key={`chunk-${chunk.chunkIndex}`}>{runText(text, start, recentStart, matches)}{recentStart < split && <span key={split} className={`fx fx-${fx}`}>{fx === "rise" || fx === "wave" ? letters(text, recentStart, split) : runText(text, recentStart, split, matches)}</span>}{split < end && <span className="reading-pending">{runText(text, split, end, matches)}</span>}</mark>);
    }
    cursor = Math.max(cursor, end);
  });
  if (cursor < text.length) nodes.push(<span key={`text-${cursor}`}>{runText(text, cursor, text.length, matches)}</span>);
  return nodes;
}

// Memoised so only paragraphs touched by the active chunk re-render while the typewriter advances.
const Paragraph = memo(function Paragraph({ part, start, chunk, reveal, from }: { part: string; start: number; chunk: TtsChunk | null; reveal: number; from: number }) {
  const local = chunk ? [{ ...chunk, startCharacter: chunk.startCharacter - start, endCharacter: chunk.endCharacter - start }] : [];
  const moment = useMemo(() => momentKind(part), [part]);
  const weather = useReadingPreferences((state) => state.weather);
  const fx = useReadingPreferences((state) => state.followFx);
  const matches = useMemo(() => weather ? weatherMatches(part) : [], [part, weather]);
  return <span data-start={start} data-end={start + part.length} data-moment={moment ?? undefined} data-weather={matches[0]?.kind}>{highlightedText(part, local, chunk?.chunkIndex ?? null, reveal - start, from - start, fx, matches)}</span>;
});

function chapterParagraphs(text: string, chunk: TtsChunk | null, reveal: number, from: number) {
  let offset = 0;
  return (text.match(/[^\n]*\n|[^\n]+$/g) ?? []).map((part) => {
    const start = offset; offset += part.length;
    const touched = chunk && chunk.startCharacter < offset && chunk.endCharacter > start;
    return <Paragraph key={start} part={part} start={start} chunk={touched ? chunk : null} reveal={touched ? reveal : 0} from={touched ? from : 0} />;
  });
}

// Reveals the active TTS chunk word by word (or sentence by sentence), paced by the playing audio.
function useTypewriter(chunk: TtsChunk | null, text: string | undefined) {
  const speaking = useTtsSession((state) => state.speechPlaying);
  const follow = useReadingPreferences((state) => state.follow);
  const lead = useReadingPreferences((state) => state.followLead);
  const [reveal, setReveal] = useState({ index: -1, end: 0, from: 0 });
  const animate = speaking && (follow === "word" || follow === "sentence") && typeof window !== "undefined" && !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  useEffect(() => {
    if (!chunk || text === undefined || !animate) return;
    let frame = 0;
    const tick = () => {
      const audio = document.querySelector("audio");
      const position = audio ? audioPosition(chunk, audio.currentTime + lead, audio.duration, text, useTtsSession.getState().marks) : null;
      if (position !== null) {
        const end = revealStop(text, position, chunk.endCharacter, follow === "sentence");
        // shortcut: after a resume jump only the last 240 characters get the effect, so a whole paragraph does not flash at once.
        setReveal((previous) => previous.index === chunk.chunkIndex && previous.end === end ? previous : { index: chunk.chunkIndex, end, from: Math.max(end - 240, previous.index === chunk.chunkIndex ? previous.end : chunk.startCharacter) });
      }
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [chunk, animate, text, follow, lead]);
  if (!chunk) return { end: 0, from: 0 };
  if (!animate) return { end: chunk.endCharacter, from: chunk.endCharacter };
  // A new chunk starts hidden until the first audio frame reports progress.
  return reveal.index === chunk.chunkIndex ? reveal : { end: chunk.startCharacter, from: chunk.startCharacter };
}

export function ReaderClient({ bookId, chapterId }: { bookId: string; chapterId: string }) {
  const router = useRouter();
  const searchParams = useSearchParams();
  const bookmarkTarget = searchParams.get("position");
  const settingsRef = useRef<HTMLDivElement | null>(null);
  const [drawerView, setDrawerView] = useState<"chapters" | "bookmarks">("chapters");
  const reading = useTtsSession((state) => state.running);
  const { focus } = useReaderSession();
  const preferences = useReadingPreferences();
  const { theme, font, fontSize, lineHeight, columnWidth, ready, syncStatus } = preferences;
  useReadingFont(font);
  const queryClient = useQueryClient();
  const saveTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [bookmarkResume, setBookmarkResume] = useState<{ chapterId: string; position: number } | null>(null);
  const [ttsChunk, setTtsChunk] = useState<TtsChunk | null>(null);
  const [viewPosition, setViewPosition] = useState(0);
  const [showHint, setShowHint] = useState(false);
  const [chapterSearch, setChapterSearch] = useState("");
  const textContainerRef = useRef<HTMLDivElement | null>(null);
  const playerContainerRef = useRef<HTMLDivElement | null>(null);
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const tocTrigger = useRef<HTMLElement | null>(null);
  const snoozed = useRef(false);
  const lastFollowedChunk = useRef<number | null>(null);
  const autoUntil = useRef(0);
  const manualUntil = useRef(0);
  const restored = useRef("");
  const prefetched = useRef("");
  const anchor = useRef({ position: 0, gap: 0, atTop: true });
  const previousFocus = useRef(focus);
  const bookQuery = useQuery({ queryKey: ["book", bookId], queryFn: () => getBook(bookId) });
  const chapterQuery = useQuery({ queryKey: ["chapter", bookId, chapterId], queryFn: () => getChapter(bookId, chapterId), staleTime: Infinity, gcTime: 30 * 60_000 });
  const progressQuery = useQuery({ queryKey: ["progress", bookId], queryFn: () => getProgress(bookId) });
  const bookmarksQuery = useQuery({ queryKey: ["bookmarks", bookId], queryFn: () => getBookmarks(bookId) });
  const { mutate: persistProgress } = useMutation({
    mutationFn: ({ nextChapterId, characterPosition }: { nextChapterId: string; characterPosition: number }) => saveProgress(bookId, nextChapterId, characterPosition),
    onSuccess: (progress) => queryClient.setQueryData(["progress", bookId], (previous: ReadingProgress | undefined) => {
      if (!previous?.chapterId) return progress;
      const order = (id: string | null) => bookQuery.data?.chapters.find((chapter) => chapter.id === id)?.chapterNumber ?? 0;
      return order(previous.chapterId) > order(progress.chapterId) || (previous.chapterId === progress.chapterId && previous.characterPosition >= progress.characterPosition) ? previous : progress;
    }),
  });
  const chapterText = chapterQuery.data?.plainText;
  const reveal = useTypewriter(ttsChunk, chapterText);
  const chapters = bookQuery.data?.chapters ?? [];
  const chapterIndex = chapters.findIndex((chapter) => chapter.id === chapterId);
  const previousChapter = chapters[chapterIndex - 1];
  const nextChapter = chapters[chapterIndex + 1];

  const inset = useCallback(() => useReaderSession.getState().focus ? 60 : 84 + (playerContainerRef.current?.offsetHeight ?? 0), []);
  const suppressSave = useCallback(() => { clearTimeout(saveTimer.current); manualUntil.current = 0; autoUntil.current = Date.now() + 800; }, []);
  const rememberView = useCallback(() => {
    const container = textContainerRef.current;
    if (!container) return;
    const position = visibleCharacter(container, inset());
    const rect = characterRange(container, position)?.getBoundingClientRect();
    anchor.current = { position, gap: rect ? Math.min(0, rect.top - inset()) : 0, atTop: window.scrollY <= 1 };
    if (!useTtsSession.getState().running) setViewPosition(position);
  }, [inset]);
  // The visible reading band: below the sticky header/player, above the bottom controls.
  const readingBand = useCallback(() => {
    const controls = document.querySelector<HTMLElement>(focus ? ".focus-controls" : ".mobile-reader-bar");
    const controlsRect = controls?.getBoundingClientRect();
    return { top: inset(), bottom: controlsRect?.height && controlsRect.top > window.innerHeight / 2 ? controlsRect.top - 16 : window.innerHeight - 24 };
  }, [focus, inset]);
  const scrollReadingEdgeTo = useCallback((top: number, viewportTop: number) => {
    suppressSave();
    window.scrollTo({ top: Math.max(0, window.scrollY + top - viewportTop), behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
  }, [suppressSave]);
  const followPassage = useCallback(() => {
    const highlights = Array.from(textContainerRef.current?.querySelectorAll<HTMLElement>(".reading-highlight") ?? []);
    const rects = highlights.flatMap((node) => Array.from(node.getClientRects())).filter((rect) => rect.height > 0);
    if (!rects.length) return;
    const top = Math.min(...rects.map((rect) => rect.top));
    const bottom = Math.max(...rects.map((rect) => rect.bottom));
    const band = readingBand();
    // Oversized passages start at the reading edge; fitting passages stay fully visible.
    if (top < band.top || bottom > band.bottom) scrollReadingEdgeTo(top, band.top);
  }, [readingBand, scrollReadingEdgeTo]);
  // Inside a passage taller than the screen, keep the word being read on screen: once it drops
  // below the reading band, turn the page so its line sits at the top of the band.
  const followWord = useCallback((position: number) => {
    const container = textContainerRef.current;
    if (!container || snoozed.current || position <= 0) return;
    const rect = characterRange(container, position - 1)?.getBoundingClientRect();
    if (!rect?.height) return;
    const band = readingBand();
    if (rect.bottom > band.bottom || rect.top < band.top) scrollReadingEdgeTo(rect.top, band.top);
  }, [readingBand, scrollReadingEdgeTo]);
  const restoreView = useCallback(() => {
    if (!textContainerRef.current) return;
    if (!snoozed.current && textContainerRef.current.querySelector(".reading-highlight")) { followPassage(); return; }
    suppressSave();
    if (anchor.current.atTop) window.scrollTo({ top: 0, behavior: "instant" });
    else scrollToCharacter(textContainerRef.current, anchor.current.position, inset() + anchor.current.gap);
    if (!useTtsSession.getState().running) setViewPosition(anchor.current.position);
  }, [followPassage, inset, suppressSave]);

  const handleTtsProgress = useCallback((characterPosition: number) => {
    setViewPosition(characterPosition);
    persistProgress({ nextChapterId: chapterId, characterPosition });
  }, [chapterId, persistProgress]);
  const bookmarkMutation = useMutation({ mutationFn: (position: number) => createBookmark(bookId, { chapterId, characterPosition: position }), onSuccess: () => queryClient.invalidateQueries({ queryKey: ["bookmarks", bookId] }) });
  const removeBookmark = useMutation({ mutationFn: (bookmarkId: string) => deleteBookmark(bookId, bookmarkId), onSuccess: () => queryClient.invalidateQueries({ queryKey: ["bookmarks", bookId] }) });

  const selectChapter = useCallback((nextChapterId: string, auto = false) => {
    suppressSave();
    dialogRef.current?.close();
    useTtsSession.setState({ running: auto, autoplayChapterId: auto ? nextChapterId : "" });
    setTtsChunk(null);
    snoozed.current = false;
    lastFollowedChunk.current = null;
    persistProgress({ nextChapterId, characterPosition: 0 });
    router.push(`/reader/${bookId}/${nextChapterId}`);
  }, [bookId, persistProgress, router, suppressSave]);

  useEffect(() => {
    snoozed.current = false;
    lastFollowedChunk.current = null;
  }, [chapterId]);

  useEffect(() => {
    if (chapterText === undefined || !ready || progressQuery.isLoading || restored.current === chapterId) return;
    const frame = requestAnimationFrame(() => {
      restored.current = chapterId;
      const requested = bookmarkTarget !== null ? Number(bookmarkTarget) : NaN;
      const position = Number.isInteger(requested) && requested >= 0 ? Math.min(chapterText.length, requested) : progressQuery.data?.chapterId === chapterId ? Math.min(chapterText.length, progressQuery.data.characterPosition) : 0;
      anchor.current = { position, gap: 0, atTop: position === 0 };
      if (anchor.current.position) restoreView();
      else { suppressSave(); window.scrollTo({ top: 0, behavior: "instant" }); rememberView(); }
    });
    return () => cancelAnimationFrame(frame);
  }, [chapterId, chapterText, ready, progressQuery.isLoading, progressQuery.data, bookmarkTarget, rememberView, restoreView, suppressSave]);

  useEffect(() => {
    if (!chapterText) return;
    let frame = 0;
    const markManual = (event?: Event) => {
      const target = event?.target;
      if (target instanceof Element && (target.closest("input,textarea,select,dialog,[popover],[contenteditable],.settings-body") || (event instanceof KeyboardEvent && target.closest("button,a,summary,audio")))) return;
      const wasAutomatic = Date.now() < autoUntil.current;
      autoUntil.current = 0;
      manualUntil.current = Date.now() + 2500;
      snoozed.current = true;
      if (wasAutomatic) window.scrollTo({ top: window.scrollY, behavior: "instant" });
    };
    const scrollbarPointer = (event: PointerEvent) => {
      if (event.clientX >= document.documentElement.clientWidth || event.clientY >= document.documentElement.clientHeight) markManual(event);
    };
    const scrollKey = (event: KeyboardEvent) => { if (["PageDown", "PageUp", "Home", "End", "ArrowDown", "ArrowUp", " "].includes(event.key)) markManual(event); };
    const handleScroll = () => {
      if (Date.now() < autoUntil.current) { autoUntil.current = Date.now() + 800; return; }
      // Native scrollbar drags do not consistently emit pointer events to the page.
      markManual();
      cancelAnimationFrame(frame); frame = requestAnimationFrame(rememberView);
      if (Date.now() < autoUntil.current || Date.now() > manualUntil.current || useTtsSession.getState().running || restored.current !== chapterId) return;
      clearTimeout(saveTimer.current);
      saveTimer.current = setTimeout(() => {
        if (useTtsSession.getState().running || Date.now() < autoUntil.current) return;
        rememberView();
        persistProgress({ nextChapterId: chapterId, characterPosition: anchor.current.position });
      }, 1500);
    };
    const finishAutomaticScroll = () => {
      // Typography may still be settling after an intermediate scroll finishes.
      if (useTtsSession.getState().running && Date.now() < autoUntil.current) { autoUntil.current = 0; rememberView(); }
    };
    window.addEventListener("scroll", handleScroll, { passive: true });
    window.addEventListener("scrollend", finishAutomaticScroll);
    window.addEventListener("wheel", markManual, { passive: true });
    window.addEventListener("touchmove", markManual, { passive: true });
    window.addEventListener("pointerdown", scrollbarPointer, { passive: true });
    window.addEventListener("keydown", scrollKey);
    return () => { clearTimeout(saveTimer.current); cancelAnimationFrame(frame); window.removeEventListener("scroll", handleScroll); window.removeEventListener("scrollend", finishAutomaticScroll); window.removeEventListener("wheel", markManual); window.removeEventListener("touchmove", markManual); window.removeEventListener("pointerdown", scrollbarPointer); window.removeEventListener("keydown", scrollKey); };
  }, [chapterId, chapterText, persistProgress, rememberView]);

  useEffect(() => {
    if (!chapterText) return;
    let frame = 0;
    const unsubscribe = useReadingPreferences.subscribe((state, previous) => {
      if (["font", "fontSize", "lineHeight", "columnWidth"].some((key) => state[key as keyof typeof state] !== previous[key as keyof typeof previous])) {
        if (Date.now() > autoUntil.current) rememberView();
        suppressSave(); cancelAnimationFrame(frame); frame = requestAnimationFrame(restoreView);
      }
    });
    let first = true;
    const observer = new ResizeObserver(() => {
      if (first) { first = false; return; }
      // Keep the anchor through font swaps that change layout after the settings commit.
      suppressSave(); cancelAnimationFrame(frame); restoreView();
    });
    if (textContainerRef.current) observer.observe(textContainerRef.current);
    if (playerContainerRef.current) observer.observe(playerContainerRef.current);
    const resize = () => { suppressSave(); cancelAnimationFrame(frame); frame = requestAnimationFrame(restoreView); };
    window.addEventListener("resize", resize);
    return () => { unsubscribe(); observer.disconnect(); window.removeEventListener("resize", resize); cancelAnimationFrame(frame); };
  }, [chapterText, rememberView, restoreView, suppressSave]);

  useEffect(() => {
    if (previousFocus.current === focus) return;
    previousFocus.current = focus;
    const frame = requestAnimationFrame(restoreView);
    return () => cancelAnimationFrame(frame);
  }, [focus, restoreView]);

  useEffect(() => {
    if (!ttsChunk) return;
    if (ttsChunk.chunkIndex === lastFollowedChunk.current) {
      if (snoozed.current) return;
    } else {
      snoozed.current = false;
      lastFollowedChunk.current = ttsChunk.chunkIndex;
    }
    const frame = requestAnimationFrame(followPassage);
    return () => cancelAnimationFrame(frame);
  }, [ttsChunk, followPassage]);
  useEffect(() => {
    if (!ttsChunk || reveal.end <= ttsChunk.startCharacter || reveal.end >= ttsChunk.endCharacter) return;
    const frame = requestAnimationFrame(() => followWord(reveal.end));
    return () => cancelAnimationFrame(frame);
  }, [ttsChunk, reveal.end, followWord]);

  useEffect(() => {
    if (!chapterText || !nextChapter || (viewPosition / chapterText.length < .7 && (ttsChunk?.endCharacter ?? 0) < chapterText.length)) return;
    if (prefetched.current === nextChapter.id) return;
    prefetched.current = nextChapter.id;
    void queryClient.prefetchQuery({ queryKey: ["chapter", bookId, nextChapter.id], queryFn: () => getChapter(bookId, nextChapter.id), staleTime: Infinity, gcTime: 30 * 60_000 });
  }, [bookId, chapterText, nextChapter, queryClient, ttsChunk, viewPosition]);

  function openToc(trigger?: HTMLElement) {
    setDrawerView("chapters");
    tocTrigger.current = trigger ?? document.activeElement as HTMLElement;
    dialogRef.current?.showModal();
  }
  useEffect(() => { const timer = setTimeout(() => setShowHint(!localStorage.getItem("gac-sach-focus-hint")), 0); return () => clearTimeout(timer); }, []);
  function toggleFocus() { localStorage.setItem("gac-sach-focus-hint", "seen"); setShowHint(false); rememberView(); suppressSave(); useReaderSession.setState({ focus: !useReaderSession.getState().focus }); }
  function jumpBookmark(targetChapter: string, position: number) {
    dialogRef.current?.close(); stopReading(); suppressSave();
    setBookmarkResume({ chapterId: targetChapter, position });
    if (targetChapter === chapterId) {
      setTtsChunk(null);
      snoozed.current = false;
      lastFollowedChunk.current = null;
      anchor.current = { position: Math.min(chapterText?.length ?? 0, position), gap: 0, atTop: position === 0 };
      restoreView();
    } else {
      restored.current = "";
      router.push(`/reader/${bookId}/${targetChapter}?position=${position}`);
    }
  }
  useEffect(() => { if (!chapterQuery.data || !bookQuery.data) return; const timer = setTimeout(() => { document.title = `${chapterQuery.data.title} · ${bookQuery.data.title} · Gác Sách`; }, 0); return () => clearTimeout(timer); }, [chapterQuery.data, bookQuery.data]);
  function stopReading() { useTtsSession.setState({ running: false, speechPlaying: false, autoplayChapterId: "" }); }
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.altKey || event.metaKey || event.shiftKey || event.defaultPrevented) return;
      if (dialogRef.current?.open) return;
      if (event.target instanceof Element && event.target.closest("input,textarea,select,button,a,summary,audio,[contenteditable]")) return;
      const key = event.key.toLowerCase();
      if (!["f", "t", "d", "escape", "arrowleft", "arrowright"].includes(key)) return;
      event.preventDefault();
      if (key === "f") toggleFocus();
      else if (key === "escape") { if (useReaderSession.getState().focus) toggleFocus(); }
      else if (key === "t") openToc();
      else if (key === "d") {
        const index = readingThemes.findIndex((option) => option.id === useReadingPreferences.getState().theme);
        useReadingPreferences.setState({ theme: readingThemes[(index + 1) % readingThemes.length].id });
      } else if (key === "arrowleft" && previousChapter) selectChapter(previousChapter.id);
      else if (key === "arrowright" && nextChapter) selectChapter(nextChapter.id);
    };
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  });

  function handleTtsChunk(chunk: TtsChunk | null) {
    setTtsChunk(chunk);
    if (chunk) { setViewPosition(chunk.startCharacter); persistProgress({ nextChapterId: chapterId, characterPosition: chunk.startCharacter }); }
  }
  const percent = chapterText?.length ? Math.min(100, Math.round(viewPosition / chapterText.length * 100)) : 0;
  const remainingMinutes = Math.ceil((chapterText?.slice(viewPosition).trim().split(/\s+/).filter(Boolean).length ?? 0) / 200);
  const activePreset = matchingPreset({ font, fontSize, lineHeight, columnWidth });
  const settings = <div className="reader-settings">
    <div className="flex w-full flex-wrap items-center gap-2.5">
      <span id="reader-font-size-label">Cỡ chữ</span>
      <span className="size-stepper">
        <button className="min-w-11" aria-label="Giảm cỡ chữ" disabled={fontSize <= 16} onClick={() => useReadingPreferences.setState({ fontSize: fontSize - 1 })}><Icon name="minus" /></button>
        <input className="w-24" aria-labelledby="reader-font-size-label" type="range" min="16" max="28" step="1" value={fontSize} onChange={(e) => useReadingPreferences.setState({ fontSize: Number(e.target.value) })} />
        <button className="min-w-11" aria-label="Tăng cỡ chữ" disabled={fontSize >= 28} onClick={() => useReadingPreferences.setState({ fontSize: fontSize + 1 })}><Icon name="plus" /></button>
      </span>
      <span>{fontSize}px</span>
    </div>
    <label>Giãn dòng <input aria-label="Giãn dòng" type="range" min="1.5" max="2.2" step="0.1" value={lineHeight} onChange={(e) => useReadingPreferences.setState({ lineHeight: Number(e.target.value) })} /> {lineHeight}</label>
    <label>Độ rộng dòng <select aria-label="Độ rộng dòng" value={columnWidth} onChange={(e) => useReadingPreferences.setState({ columnWidth: Number(e.target.value) as 60 | 68 | 75 })}>{[60,68,75].map((width) => <option key={width} value={width}>{width} ký tự</option>)}</select></label>
    <label>Font chữ <select aria-label="Font chữ" value={font} onChange={(e) => useReadingPreferences.setState({ font: e.target.value as ReadingFont })}>{readingFonts.map((option) => <option key={option.id} value={option.id}>{option.label}</option>)}</select></label>
    <span className="text-muted">Bộ cài đặt nhanh</span><div className="theme-options" role="group" aria-label="Bộ cài đặt nhanh">{typographyPresets.map((preset) => <button className="theme-option" title={preset.hint} aria-pressed={activePreset === preset.id} key={preset.id} onClick={() => useReadingPreferences.setState({ font: preset.font, fontSize: preset.fontSize, lineHeight: preset.lineHeight, columnWidth: preset.columnWidth })}>{preset.name}</button>)}</div>
    <button className="settings-reset" onClick={() => { const { font, fontSize, lineHeight, columnWidth } = defaultPreferences; useReadingPreferences.setState({ font, fontSize, lineHeight, columnWidth }); }}>Đặt lại cỡ chữ, giãn dòng, độ rộng</button>
    <details className="player-settings w-full">
      <summary>Giao diện</summary>
      <p className="mb-2 text-muted">Mẫu phối sẵn</p>
      <div className="mb-4 grid w-full gap-2" role="group" aria-label="Mẫu giao diện">
        {readingTemplates.map((template) => {
          const values = template.preferences;
          const selected = theme === values.theme && font === values.font && fontSize === values.fontSize
            && lineHeight === values.lineHeight && columnWidth === values.columnWidth;
          const palette = readingThemes.find((option) => option.id === values.theme)!;
          return <button type="button" className="theme-option w-full text-left" aria-label={template.name} aria-describedby={`reading-template-${template.id}`} aria-pressed={selected} key={template.id} onClick={() => useReadingPreferences.setState(values)}>
            <span className="h-12 w-14 shrink-0 rounded" aria-hidden="true" style={themeSwatchStyle(palette)} />
            <span className="grid flex-1 gap-1"><strong>{template.name}</strong><span id={`reading-template-${template.id}`} className="text-sm text-muted">{template.description}</span></span>
            {selected && <span className="text-xs">Đang dùng</span>}
          </button>;
        })}
      </div>
      <p className="mb-2 text-muted">Màu nền riêng</p>
      <div className="theme-options" role="group" aria-label="Theme giao diện">
        {readingThemes.map((option) => <button className="theme-option" aria-pressed={theme === option.id} key={option.id} onClick={() => useReadingPreferences.setState({ theme: option.id })}><span className="theme-swatch" aria-hidden="true" style={themeSwatchStyle(option)} />{option.name}</button>)}
      </div>
    </details>
  </div>;

  if (bookQuery.isLoading || chapterQuery.isLoading) return <main className="reading-surface min-h-screen p-8" aria-busy="true"><p className="subtle">Đang mở chương…</p><div className="reader-skeleton mx-auto max-w-2xl" aria-hidden="true">{[1,2,3,4,5].map((line) => <div key={line} />)}</div>{reading && <button className="primary-button" onClick={stopReading}>■ Dừng</button>}</main>;
  if (bookQuery.isError || chapterQuery.isError || !bookQuery.data || !chapterQuery.data) return <main className="reading-surface grid min-h-screen place-items-center"><div><Link href="/library">Không tìm thấy chương. Về thư viện</Link>{reading && <button className="primary-button ml-3" onClick={stopReading}>■ Dừng</button>}</div></main>;
  const bookmarkPosition = viewPosition;
  const bookPercent = chapters.length ? Math.round((Math.max(0, chapterIndex) + percent / 100) / chapters.length * 100) : 0;
  const fold = (value: string) => value.normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/đ/g,"d").replace(/Đ/g,"D").toLowerCase();
  // Imported text usually repeats the title; keep it in the text so TTS offsets stay intact.
  const titleInText = chapterQuery.data.plainText.startsWith(chapterQuery.data.title.trim());
  return <main className={`min-h-screen reading-surface reader-page ${focus ? "reader-focus" : ""}`}>
    <header className="site-header sticky top-0 z-20 reader-header">
      <Link className="inline-flex min-h-11 items-center gap-2 whitespace-nowrap text-sm font-semibold text-(--accent) underline-offset-4 hover:underline" href={`/library/${bookId}`}>
        <Icon name="left" />
        Về sách
      </Link>
      <div className="flex items-center gap-3"><button onClick={(e) => openToc(e.currentTarget)}>Mục lục</button><button aria-label="Tùy chỉnh chữ và không gian" popoverTarget="reader-preferences">Aa</button><button onClick={toggleFocus}>Tập trung</button></div>
    </header>
    <div className="chapter-progress" role="progressbar" aria-label="Tiến độ chương" aria-valuemin={0} aria-valuemax={100} aria-valuenow={percent}><span style={{ width: `${percent}%` }} /></div>
    <article className="reader-column px-6 py-8 md:px-8" style={{ maxWidth: `calc(${columnWidth}ch + 4rem)`, fontSize, fontFamily: readingFontFamily(font) }}>
      <div className="reader-title"><p className="text-sm text-muted">{bookQuery.data.author}</p><h1 className={titleInText ? "sr-only" : "mt-2 text-3xl font-semibold md:text-4xl"}>{chapterQuery.data.title}</h1></div>
      <div ref={playerContainerRef} className="sticky top-16 z-10 mt-5 rounded-xl reader-dock reading-surface"><TtsPlayer onLayoutChange={() => { if (Date.now() > autoUntil.current) rememberView(); suppressSave(); }} key={`${chapterId}-${bookmarkResume?.chapterId === chapterId ? bookmarkResume.position : "default"}`} chapterId={chapterId} nextChapterId={nextChapter?.id} initialPosition={progressQuery.isLoading ? undefined : bookmarkResume?.chapterId === chapterId ? bookmarkResume.position : bookmarkTarget !== null && Number.isInteger(Number(bookmarkTarget)) && Number(bookmarkTarget) >= 0 ? Number(bookmarkTarget) : progressQuery.data?.chapterId === chapterId ? progressQuery.data.characterPosition : 0} onProgress={handleTtsProgress} onChunkChange={handleTtsChunk} onComplete={() => {
        if (!useTtsSession.getState().running) return;
        if (nextChapter) selectChapter(nextChapter.id, true);
        else stopReading();
      }} /></div>
      <div className="reader-tools mt-4 flex flex-wrap items-center gap-3 text-sm"><button disabled={bookmarkMutation.isPending} onClick={() => bookmarkMutation.mutate(bookmarkPosition)}><Icon name="bookmark" /> Lưu dấu trang</button><button onClick={(e) => { openToc(e.currentTarget); setDrawerView("bookmarks"); }}>{bookmarksQuery.data?.length ?? 0} dấu trang</button></div>
      {bookmarkMutation.isError && <p className="error-message" role="alert">Không lưu được dấu trang.</p>}
      {showHint && <p className="reader-tools subtle mt-3">Dùng nút Tập trung hoặc phím F để ẩn điều khiển. Chạm vào chữ vẫn chọn văn bản bình thường. <button aria-label="Ẩn gợi ý tập trung" onClick={() => { localStorage.setItem("gac-sach-focus-hint", "seen"); setShowHint(false); }}>Đã hiểu</button></p>}
      <p className="reader-estimate subtle mt-4">{percent}% chương · {bookPercent}% cả sách · Còn khoảng {remainingMinutes} phút đọc</p>
      <div ref={textContainerRef} data-follow={preferences.follow} className={`reader-text whitespace-pre-line ${titleInText ? "title-in-text mt-2" : "mt-8"}`} style={{ fontFamily: "inherit", lineHeight }}>{chapterParagraphs(chapterQuery.data.plainText, ttsChunk, reveal.end, reveal.from)}</div>
      <CultivationMoments containerRef={textContainerRef} text={chapterQuery.data.plainText} />
      <footer className="reader-tools mt-14 flex justify-between border-t border-current/10 pb-40 pt-5 text-sm"><button disabled={!previousChapter} onClick={() => previousChapter && selectChapter(previousChapter.id)}>← Chương trước</button><button disabled={!nextChapter} onClick={() => nextChapter && selectChapter(nextChapter.id)}>Chương sau →</button></footer>
    </article>
    <nav className="mobile-reader-bar" aria-label="Điều khiển đọc"><button onClick={(e) => openToc(e.currentTarget)}>Mục lục</button><button aria-label="Tùy chỉnh chữ và không gian" popoverTarget="reader-preferences">Aa</button><button onClick={toggleFocus}>{focus ? "Thoát tập trung" : "Tập trung"}</button>{reading && <button onClick={stopReading}>Dừng đọc</button>}</nav>
    {focus && <div className="focus-controls"><button onClick={toggleFocus}>Thoát tập trung</button>{reading && <button onClick={stopReading}>Dừng đọc</button>}</div>}
    <div id="reader-preferences" ref={settingsRef} popover="auto" className="reader-settings-popover" aria-label="Tùy chỉnh chữ và không gian" onToggle={(event) => {
      const sheet = event.currentTarget;
      if (event.target !== sheet || event.newState !== "open") return;
      sheet.querySelectorAll<HTMLDetailsElement>("details[open]").forEach((disclosure) => { disclosure.open = false; });
      sheet.scrollTop = 0;
    }}>
      <div className="drawer-header"><h2>Chữ & không gian</h2><button autoFocus aria-label="Đóng tùy chỉnh" onClick={() => settingsRef.current?.hidePopover()}><Icon name="close" /></button></div>
      {settings}
      <details className="player-settings">
        <summary>Âm nền và hiệu ứng chuyển động</summary>
        <AtmosphereControls />
      </details>
      <p className="mt-3 subtle" role="status">{syncStatus === "saved" ? "Đã đồng bộ tùy chỉnh" : syncStatus === "offline" ? "Đang dùng cấu hình trên máy · sẽ đồng bộ khi có kết nối" : "Đang đồng bộ tùy chỉnh…"}</p>
      <p className="subtle shortcut-hint">Phím tắt: F tập trung · T mục lục · D đổi giao diện · ← → đổi chương</p>
    </div>
    <dialog ref={dialogRef} className="chapter-drawer" aria-labelledby="toc-title" onClose={() => tocTrigger.current?.focus()}><div className="drawer-header"><h2 id="toc-title">Mục lục & dấu trang</h2><button aria-label="Đóng mục lục" onClick={() => dialogRef.current?.close()}>Đóng</button></div><p className="subtle">{bookQuery.data.title}</p><div className="drawer-switch" role="group" aria-label="Nội dung điều hướng"><button aria-pressed={drawerView === "chapters"} onClick={() => setDrawerView("chapters")}>Chương</button><button aria-pressed={drawerView === "bookmarks"} onClick={() => setDrawerView("bookmarks")}>Dấu trang ({bookmarksQuery.data?.length ?? 0})</button></div>{drawerView === "chapters" ? <><label className="block mt-5">Tìm chương<input className="chapter-search" aria-label="Tìm chương" value={chapterSearch} onChange={(e) => setChapterSearch(e.target.value)} /></label><ol className="chapter-list">{chapters.filter((chapter) => fold(chapter.title).includes(fold(chapterSearch))).map((chapter) => <li key={chapter.id}><button aria-current={chapter.id === chapterId ? "page" : undefined} onClick={() => selectChapter(chapter.id)}><span>{chapter.chapterNumber}. {chapter.title}</span><span className="subtle">{chapter.id === progressQuery.data?.chapterId ? "Đọc tới đây" : chapter.id === chapterId ? "Đang mở" : ""}</span></button></li>)}</ol></> : <div className="bookmark-list">
      {bookmarksQuery.isLoading && <p role="status">Đang tải dấu trang…</p>}
      {bookmarksQuery.isError && <p className="error-message" role="alert">Không tải được dấu trang.</p>}
      {bookmarksQuery.data?.length === 0 && <p className="subtle">Lưu dấu trang để trở lại đoạn yêu thích.</p>}
      {bookmarksQuery.data?.map((bookmark) => <div key={bookmark.id}><button className="bookmark-jump" onClick={() => jumpBookmark(bookmark.chapterId, bookmark.characterPosition)}><strong>{bookmark.chapterTitle || chapters.find((chapter) => chapter.id === bookmark.chapterId)?.title || "Chương đã lưu"}</strong><span>{bookmark.excerpt || (bookmark.chapterId === chapterId ? chapterText?.slice(Math.max(0, bookmark.characterPosition-20), bookmark.characterPosition+40).trim() : "Mở đoạn đã đánh dấu")}</span>{bookmark.note && <small>{bookmark.note}</small>}</button><button aria-label={`Xóa dấu trang ${bookmark.chapterTitle || bookmark.id}`} disabled={removeBookmark.isPending} onClick={() => removeBookmark.mutate(bookmark.id)}>Xóa</button></div>)}
      {removeBookmark.isError && <p className="error-message" role="alert">Không xóa được dấu trang.</p>}
    </div>}</dialog>
  </main>;
}
