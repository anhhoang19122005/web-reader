"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, List, Maximize } from "lucide-react";
import Link from "next/link";
import { useRouter, useSearchParams } from "next/navigation";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createBookmark, deleteBookmark, getBook, getBookmarks, getChapter, getProgress, saveProgress, TtsChunk, type ReadingProgress } from "../lib/api";
import { Icon } from "./Icon";
import { CultivationMoments } from "./CultivationMoments";
import { ReaderPreferencesPanel } from "./ReaderPreferencesPanel";
import { Button, buttonVariants } from "./ui/button";
import { Input } from "./ui/input";
import { Progress } from "./ui/progress";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";
import { momentKind } from "../lib/cultivation-moments";
import { weatherMatches, type WeatherMatch } from "../lib/weather-words";
import { TtsPlayer } from "./TtsPlayer";
import { readingFontFamily } from "../lib/reading-fonts";
import { useReadingFont } from "../lib/use-reading-font";
import { readingThemes, useReadingPreferences, useReaderSession, type FollowFx } from "../lib/reading-preferences";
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
  const [panel, setPanel] = useState<"contents" | "preferences" | null>(null);
  const panelTrigger = useRef<HTMLElement | null>(null);
  const [drawerView, setDrawerView] = useState<"chapters" | "bookmarks">("chapters");
  const reading = useTtsSession((state) => state.running);
  const { focus } = useReaderSession();
  const preferences = useReadingPreferences();
  const { font, fontSize, lineHeight, columnWidth, ready } = preferences;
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

  const inset = useCallback(() => useReaderSession.getState().focus ? 60 : 84, []);
  const suppressSave = useCallback(() => { clearTimeout(saveTimer.current); manualUntil.current = 0; autoUntil.current = Date.now() + 800; }, []);
  const rememberView = useCallback(() => {
    const container = textContainerRef.current;
    if (!container) return;
    const position = visibleCharacter(container, inset());
    const rect = characterRange(container, position)?.getBoundingClientRect();
    anchor.current = { position, gap: rect ? Math.min(0, rect.top - inset()) : 0, atTop: window.scrollY <= 1 };
    if (!useTtsSession.getState().running) setViewPosition(position);
  }, [inset]);
  // Keep followed passages between the header and the bottom controls.
  const readingBand = useCallback(() => {
    const controls = focus ? document.querySelector<HTMLElement>(".focus-controls") : playerContainerRef.current;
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
    setPanel(null);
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
      const player = playerContainerRef.current;
      player?.closest<HTMLElement>(".reader-page")?.style.setProperty("--reader-dock-height", `${player.offsetHeight}px`);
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

  function openToc(trigger?: HTMLElement, view: "chapters" | "bookmarks" = "chapters") {
    setDrawerView(view);
    panelTrigger.current = trigger ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    setPanel("contents");
  }
  useEffect(() => { const timer = setTimeout(() => setShowHint(!localStorage.getItem("gac-sach-focus-hint")), 0); return () => clearTimeout(timer); }, []);
  function toggleFocus() { localStorage.setItem("gac-sach-focus-hint", "seen"); setShowHint(false); rememberView(); suppressSave(); useReaderSession.setState({ focus: !useReaderSession.getState().focus }); }
  function jumpBookmark(targetChapter: string, position: number) {
    setPanel(null); stopReading(); suppressSave();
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
      if (panel) return;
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
  if (bookQuery.isLoading || chapterQuery.isLoading) return <main className="reading-surface min-h-screen p-8" aria-busy="true"><p className="subtle">Đang mở chương…</p><div className="reader-skeleton mx-auto max-w-2xl" aria-hidden="true">{[1,2,3,4,5].map((line) => <div key={line} />)}</div>{reading && <button className="primary-button" onClick={stopReading}>■ Dừng</button>}</main>;
  if (bookQuery.isError || chapterQuery.isError || !bookQuery.data || !chapterQuery.data) return <main className="reading-surface grid min-h-screen place-items-center"><div><Link href="/library">Không tìm thấy chương. Về thư viện</Link>{reading && <button className="primary-button ml-3" onClick={stopReading}>■ Dừng</button>}</div></main>;
  const bookmarkPosition = viewPosition;
  const bookPercent = chapters.length ? Math.round((Math.max(0, chapterIndex) + percent / 100) / chapters.length * 100) : 0;
  const fold = (value: string) => value.normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/đ/g,"d").replace(/Đ/g,"D").toLowerCase();
  // Imported text usually repeats the title; keep it in the text so TTS offsets stay intact.
  const titleInText = chapterQuery.data.plainText.startsWith(chapterQuery.data.title.trim());
  return <main className={`min-h-screen reading-surface reader-page ${focus ? "reader-focus" : ""}`}>
    <header className="site-header sticky top-0 z-20 reader-header">
      <Link className={buttonVariants({ variant: "ghost", className: "min-h-11 px-2 sm:px-3" })} href={`/library/${bookId}`}>
        <ChevronLeft aria-hidden="true" /> Về sách
      </Link>
      <nav className="flex items-center gap-1.5 sm:gap-2" aria-label="Điều khiển đọc">
        <Button variant="outline" aria-haspopup="dialog" aria-expanded={panel === "contents"} onClick={(event) => openToc(event.currentTarget)}>
          <List aria-hidden="true" /> Mục lục
        </Button>
        <Button variant="outline" size="icon" aria-haspopup="dialog" aria-expanded={panel === "preferences"} aria-label="Tùy chỉnh chữ và không gian" onClick={(event) => {
          panelTrigger.current = event.currentTarget;
          setPanel("preferences");
        }}>Aa</Button>
        <Button variant="outline" size="icon" aria-label="Tập trung" title="Tập trung (F)" onClick={toggleFocus}><Maximize aria-hidden="true" /></Button>
      </nav>
    </header>
    <Progress className="reader-chapter-progress" value={percent} aria-label="Tiến độ chương" />
    <article className="reader-column px-5 py-8 sm:px-8 md:pt-12" style={{ maxWidth: `calc(${columnWidth}ch + 4rem)`, fontSize, fontFamily: readingFontFamily(font) }}>
      <div className="reader-title text-center">
        <p className="reader-book-title text-muted">{bookQuery.data.title}</p>
        <h1 className={titleInText ? "sr-only" : "reader-chapter-title"}>{chapterQuery.data.title}</h1>
        {chapterIndex >= 0 && <p className="reader-chapter-number subtle">Chương {chapters[chapterIndex].chapterNumber}</p>}
      </div>
      <div ref={textContainerRef} data-follow={preferences.follow} className={`reader-text whitespace-pre-line ${titleInText ? "title-in-text mt-3" : "mt-8"}`} style={{ fontFamily: "inherit", lineHeight }}>
        {chapterParagraphs(chapterQuery.data.plainText, ttsChunk, reveal.end, reveal.from)}
      </div>
      <CultivationMoments containerRef={textContainerRef} text={chapterQuery.data.plainText} />
      <footer className="reader-tools reader-footer mt-10 border-t border-border pt-4 font-sans text-sm">
        <div className="flex items-center justify-between gap-2">
          <Button variant="outline" disabled={!previousChapter} onClick={() => previousChapter && selectChapter(previousChapter.id)}><ChevronLeft aria-hidden="true" />Chương trước</Button>
          <Button variant="outline" disabled={!nextChapter} onClick={() => nextChapter && selectChapter(nextChapter.id)}>Chương sau<ChevronRight aria-hidden="true" /></Button>
        </div>
        <div className="mt-2 flex flex-wrap items-center gap-1.5">
          <Button variant="ghost" disabled={bookmarkMutation.isPending} onClick={() => bookmarkMutation.mutate(bookmarkPosition)}><Icon name="bookmark" /> Lưu dấu trang</Button>
          <Button variant="ghost" aria-haspopup="dialog" onClick={(event) => openToc(event.currentTarget, "bookmarks")}>{bookmarksQuery.data?.length ?? 0} dấu trang</Button>
        </div>
        {bookmarkMutation.isError && <p className="error-message" role="alert">Không lưu được dấu trang.</p>}
        {showHint && <p className="subtle mt-2">Dùng nút Tập trung hoặc phím F để ẩn điều khiển. <Button variant="ghost" aria-label="Ẩn gợi ý tập trung" onClick={() => {
          localStorage.setItem("gac-sach-focus-hint", "seen");
          setShowHint(false);
        }}>Đã hiểu</Button></p>}
        <p className="subtle mt-2">{percent}% chương · {bookPercent}% cả sách · Còn khoảng {remainingMinutes} phút đọc</p>
      </footer>
    </article>
    <div ref={playerContainerRef} className="reader-dock reader-audio-dock">
      <TtsPlayer
        key={`${chapterId}-${bookmarkResume?.chapterId === chapterId ? bookmarkResume.position : "default"}`}
        chapterId={chapterId}
        bookId={bookId}
        nextChapterId={nextChapter?.id}
        initialPosition={progressQuery.isLoading ? undefined : bookmarkResume?.chapterId === chapterId ? bookmarkResume.position : bookmarkTarget !== null && Number.isInteger(Number(bookmarkTarget)) && Number(bookmarkTarget) >= 0 ? Number(bookmarkTarget) : progressQuery.data?.chapterId === chapterId ? progressQuery.data.characterPosition : 0}
        onProgress={handleTtsProgress}
        onChunkChange={handleTtsChunk}
        onLayoutChange={() => { if (Date.now() > autoUntil.current) rememberView(); suppressSave(); }}
        onComplete={() => {
          if (!useTtsSession.getState().running) return;
          if (nextChapter) selectChapter(nextChapter.id, true);
          else stopReading();
        }}
      />
    </div>
    {focus && <div className="focus-controls">
      <Button variant="ghost" onClick={toggleFocus}>Thoát tập trung</Button>
      {reading && <Button variant="ghost" onClick={stopReading}>Dừng đọc</Button>}
    </div>}
    <ReaderPreferencesPanel open={panel === "preferences"} onOpenChange={(open) => { if (!open) setPanel(null); }} trigger={panelTrigger} />
    <Sheet open={panel === "contents"} onOpenChange={(open) => { if (!open) setPanel(null); }}>
      <SheetContent className="reader-panel w-full max-w-[28rem] sm:max-w-[28rem]" finalFocus={panelTrigger}>
        <SheetHeader className="px-5 pt-5 pb-0 pr-14">
          <SheetTitle className="book-title font-semibold">Mục lục &amp; dấu trang</SheetTitle>
          <SheetDescription>{bookQuery.data.title}</SheetDescription>
        </SheetHeader>
        <div className="reader-panel-scroll">
          <Tabs value={drawerView} onValueChange={(view) => setDrawerView(view === "bookmarks" ? "bookmarks" : "chapters")}>
            <TabsList className="h-11 w-full" aria-label="Nội dung điều hướng">
              <TabsTrigger value="chapters">Chương</TabsTrigger>
              <TabsTrigger value="bookmarks">Dấu trang ({bookmarksQuery.data?.length ?? 0})</TabsTrigger>
            </TabsList>
            <TabsContent value="chapters" className="pt-4">
              <Input type="search" className="h-11" placeholder="Tìm chương" aria-label="Tìm chương" value={chapterSearch} onChange={(event) => setChapterSearch(event.target.value)} />
              <ol className="mt-3 divide-y divide-border">
                {chapters.filter((chapter) => fold(chapter.title).includes(fold(chapterSearch))).map((chapter) => (
                  <li key={chapter.id}>
                    <Button variant="ghost" className="h-auto min-h-11 w-full justify-between gap-3 py-2 text-left whitespace-normal aria-[current=page]:bg-accent aria-[current=page]:text-primary" aria-current={chapter.id === chapterId ? "page" : undefined} onClick={() => selectChapter(chapter.id)}>
                      <span>{chapter.chapterNumber}. {chapter.title}</span>
                      <span className="subtle shrink-0">{chapter.id === progressQuery.data?.chapterId ? "Đọc tới đây" : chapter.id === chapterId ? "Đang mở" : ""}</span>
                    </Button>
                  </li>
                ))}
              </ol>
            </TabsContent>
            <TabsContent value="bookmarks" className="bookmark-list pt-4">
              <Button variant="outline" className="min-h-11" disabled={bookmarkMutation.isPending} onClick={() => bookmarkMutation.mutate(bookmarkPosition)}>Lưu vị trí đang đọc</Button>
              {bookmarkMutation.isError && <p className="error-message" role="alert">Không lưu được dấu trang.</p>}
              {bookmarksQuery.isLoading && <p className="subtle mt-3" role="status">Đang tải dấu trang…</p>}
              {bookmarksQuery.isError && <p className="error-message" role="alert">Không tải được dấu trang.</p>}
              {bookmarksQuery.data?.length === 0 && <p className="subtle mt-3">Chưa có dấu trang.</p>}
              {bookmarksQuery.data?.map((bookmark) => <div key={bookmark.id}>
                <button className="bookmark-jump" onClick={() => jumpBookmark(bookmark.chapterId, bookmark.characterPosition)}>
                  <strong>{bookmark.chapterTitle || chapters.find((chapter) => chapter.id === bookmark.chapterId)?.title || "Chương đã lưu"}</strong>
                  <span>{bookmark.excerpt || (bookmark.chapterId === chapterId ? chapterText?.slice(Math.max(0, bookmark.characterPosition - 20), bookmark.characterPosition + 40).trim() : "Mở đoạn đã đánh dấu")}</span>
                  {bookmark.note && <small>{bookmark.note}</small>}
                </button>
                <Button variant="ghost" className="min-h-11" aria-label={`Xóa dấu trang ${bookmark.chapterTitle || bookmark.id}`} disabled={removeBookmark.isPending} onClick={() => removeBookmark.mutate(bookmark.id)}>Xóa</Button>
              </div>)}
              {removeBookmark.isError && <p className="error-message" role="alert">Không xóa được dấu trang.</p>}
            </TabsContent>
          </Tabs>
        </div>
      </SheetContent>
    </Sheet>
  </main>;
}
