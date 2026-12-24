"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import { Icon } from "./Icon";
import { Button } from "./ui/button";
import { audioUrl, generateTts, getTtsChunks, getTtsVoices, type TtsChunk, type TtsGenerateResponse, type TtsMode } from "../lib/api";
import { useTtsSession } from "../lib/tts-session";
import { followFxOptions, followOptions, useReadingPreferences } from "../lib/reading-preferences";
import { audioPosition, resumePoint } from "../lib/tts-progress";
import { setDialogueRole, useDialogueCast } from "../lib/dialogue-cast";

const providerLabels: Record<string, string> = { edge: "Edge-TTS", saydi: "SaydiVoice", mock: "Demo", local: "Local · Offline", vieneu: "VieNeu · Local" };
const ttsAudioCacheTime = 24 * 60 * 60 * 1000;
type TtsPayload = Parameters<typeof generateTts>[0];

// play() rejects with AbortError when pause() or a new src arrives before it settles.
const isPlayInterrupted = (exception: unknown) => exception instanceof DOMException && exception.name === "AbortError";
type BufferedAudio = { index: number; settings: string; url: string };
type PendingAudio = { index: number; settings: string; controller: AbortController };

function ttsAudioKey(payload: TtsPayload, chunkText: string, provider: string) {
  return ["tts-audio", payload.chapterId, payload.mode, payload.chunkIndex, chunkText, provider, payload.voiceId, payload.speakingRate, payload.pitch, payload.volume] as const;
}

export function TtsPlayer({ bookId, chapterId, nextChapterId, initialPosition, onProgress, onChunkChange, onComplete, onLayoutChange }: { bookId: string; chapterId: string; nextChapterId?: string; initialPosition: number | undefined; onProgress: (position: number) => void; onChunkChange: (chunk: TtsChunk | null, info?: { auto: boolean }) => void; onComplete?: () => void; onLayoutChange?: () => void }) {
  const audioRef = useRef<HTMLAudioElement>(null);
  const [chunkIndex, setChunkIndex] = useState(-1);
  const pendingSeek = useRef<number | null>(null);
  const durationSeconds = useRef(0);
  const loadedAudioKey = useRef("");
  const follow = useReadingPreferences((state) => state.follow);
  const followLead = useReadingPreferences((state) => state.followLead);
  const followFx = useReadingPreferences((state) => state.followFx);
  const savedVoiceId = useReadingPreferences((state) => state.ttsVoiceId);
  const mode: TtsMode | undefined = useReadingPreferences((state) => state.ttsDialogue) ? "dialogue-v1" : undefined;
  const maleVoiceId = useReadingPreferences((state) => state.ttsMaleVoiceId);
  const femaleVoiceId = useReadingPreferences((state) => state.ttsFemaleVoiceId);
  const [modePosition, setModePosition] = useState<number>();
  const [settingsOpen, setSettingsOpen] = useState(false);
  const preferencesReady = useReadingPreferences((state) => state.ready);
  const { speakingRate, pitch, volume, playbackRate, preset, provider, running, speechPlaying, autoplayChapterId } = useTtsSession();
  const setSpeakingRate = (speakingRate: number) => useTtsSession.setState({ speakingRate });
  const setPitch = (pitch: number) => useTtsSession.setState({ pitch });
  const setVolume = (volume: number) => useTtsSession.setState({ volume });
  const setPlaybackRate = (playbackRate: number) => useTtsSession.setState({ playbackRate });
  const setPreset = (preset: string) => useTtsSession.setState({ preset });
  const setProvider = (provider: string) => useTtsSession.setState({ provider });
  const [error, setError] = useState("");
  const [isGenerating, setIsGenerating] = useState(false);
  const playVersion = useRef(0);
  const settingsVersion = useRef(0);
  const activeIndex = useRef(-1);
  const activeChunk = useRef<TtsChunk | null>(null);
  const activeAudioKey = useRef("");
  const bufferedAudio = useRef(new Map<string, BufferedAudio>());
  const pendingAudio = useRef(new Map<string, PendingAudio>());
  const queryClient = useQueryClient();
  const voices = useQuery({ queryKey: ["tts-voices"], queryFn: getTtsVoices, staleTime: 300_000 });
  const chunks = useQuery({ queryKey: ["tts-chunks", chapterId, mode], queryFn: () => getTtsChunks(chapterId, mode), enabled: preferencesReady });
  const cast = useDialogueCast(bookId);
  const speakers = new Map<string, string>();
  for (const chunk of chunks.data ?? []) {
    if (chunk.speaker) speakers.set(chunk.speaker.normalize("NFC").toLowerCase(), chunk.speaker);
  }
  const resume = resumePoint(chunks.data ?? [], modePosition ?? initialPosition ?? 0);
  const displayedIndex = chunkIndex < 0 ? resume.index : chunkIndex;
  const liveReading = running && chunkIndex >= 0;
  const audioReady = preferencesReady && !voices.isLoading && !chunks.isLoading && initialPosition !== undefined;

  useEffect(() => {
    if (!running) {
      playVersion.current++;
      audioRef.current?.pause();
    }
  }, [running]);

  useEffect(() => {
    const audio = audioRef.current;
    if (!audioReady || !audio || !chunks.data) return;
    let lastSaved = 0;
    const report = (force = false) => {
      const chunk = activeChunk.current;
      if (!chunk || pendingSeek.current !== null || (!force && Date.now() - lastSaved < 5000)) return;
      const position = audioPosition(chunk, audio.currentTime, Number.isFinite(audio.duration) ? audio.duration : durationSeconds.current);
      if (position === null) return;
      lastSaved = Date.now();
      onProgress(position);
    };
    const tick = () => report();
    const flush = () => report(true);
    const hide = () => { if (document.visibilityState === "hidden") flush(); };
    audio.addEventListener("timeupdate", tick);
    audio.addEventListener("pause", flush);
    audio.addEventListener("ended", flush);
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", hide);
    return () => {
      flush();
      audio.pause();
      audio.removeEventListener("timeupdate", tick);
      audio.removeEventListener("pause", flush);
      audio.removeEventListener("ended", flush);
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [chunks.data, audioReady, onProgress]);

  function restoreAudioPosition() {
    const audio = audioRef.current;
    if (!audio || pendingSeek.current === null) return;
    const duration = Number.isFinite(audio.duration) ? audio.duration : durationSeconds.current;
    if (duration > 0) {
      audio.currentTime = duration * pendingSeek.current;
      pendingSeek.current = null;
    }
  }
  const allVoices = voices.data ?? [];
  const providers = Array.from(new Set(allVoices.map((voice) => voice.provider)));
  const activeProvider = providers.includes(provider) ? provider : "all";
  const visibleVoices = activeProvider === "all" ? allVoices : allVoices.filter((voice) => voice.provider === activeProvider);
  const selectedVoiceInfo = visibleVoices.find((voice) => voice.id === savedVoiceId)
    ?? visibleVoices.find((voice) => voice.provider === "local")
    ?? visibleVoices.find((voice) => voice.provider === "edge")
    ?? visibleVoices[0];
  const selectedVoice = selectedVoiceInfo?.id ?? "";
  const isVieNeu = selectedVoiceInfo?.provider === "vieneu";
  const isFixedPitchProvider = selectedVoiceInfo?.provider === "saydi" || selectedVoiceInfo?.provider === "local" || isVieNeu;
  const effectiveRate = isVieNeu ? 1 : speakingRate;
  const audioSettings = JSON.stringify([chapterId, mode, selectedVoice, maleVoiceId, femaleVoiceId, speakingRate, pitch, cast.raw]);

  useEffect(() => {
    const buffered = bufferedAudio.current;
    const pending = pendingAudio.current;
    const playback = playVersion;
    const settings = settingsVersion;
    const audio = audioRef.current;
    return () => {
      playback.current++;
      settings.current++;
      audio?.pause();
      useTtsSession.setState({ speechPlaying: false });
      if (!useTtsSession.getState().autoplayChapterId) useTtsSession.setState({ running: false });
      for (const entry of pending.values()) entry.controller.abort();
      pending.clear();
      for (const entry of buffered.values()) URL.revokeObjectURL(entry.url);
      buffered.clear();
    };
  }, []);

  useEffect(() => {
    if (autoplayChapterId !== chapterId || !running) return;
    if (voices.isError || chunks.isError || (voices.data && !voices.data.length) || (chunks.data && !chunks.data.length)) {
      useTtsSession.setState({ running: false, speechPlaying: false, autoplayChapterId: "" });
      return;
    }
    if (!audioReady || !selectedVoice || !chunks.data?.length) return;
    const timer = setTimeout(() => {
      if (useTtsSession.getState().autoplayChapterId !== chapterId) return;
      useTtsSession.setState({ autoplayChapterId: "" });
      void play(0, true);
    }, 0);
    return () => clearTimeout(timer);
    // Playback starts once, after both queries and local preferences are ready.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chapterId, autoplayChapterId, running, selectedVoice, chunks.data, voices.isError, chunks.isError, audioReady]);

  function stop() {
    invalidateSetting();
    useTtsSession.setState({ running: false, speechPlaying: false, autoplayChapterId: "" });
    audioRef.current?.pause();
    onChunkChange(null);
  }

  function invalidateSetting() {
    settingsVersion.current++;
    playVersion.current++;
    setIsGenerating(false);
    for (const entry of pendingAudio.current.values()) entry.controller.abort();
    pendingAudio.current.clear();
  }

  const resetDialoguePlayback = useEffectEvent(() => {
    const audio = audioRef.current;
    const chunk = activeChunk.current;
    if (audio && chunk) {
      const position = audioPosition(chunk, audio.currentTime, audio.duration) ?? chunk.startCharacter;
      setModePosition(position);
      onProgress(position);
    }
    stop();
    activeIndex.current = -1;
    activeChunk.current = null;
    loadedAudioKey.current = "";
    activeAudioKey.current = "";
    pendingSeek.current = null;
    audio?.removeAttribute("src");
    audio?.load();
    setChunkIndex(-1);
    setError("");
  });

  useEffect(() => useReadingPreferences.subscribe((state, previous) => {
    if (Boolean(state.ttsDialogue) !== Boolean(previous.ttsDialogue)) resetDialoguePlayback();
  }), []);

  function requestFor(targetChapter: string, chunk: TtsChunk) {
    const role = (chunk.speaker ? cast.roleFor(chunk.speaker) : undefined) ?? chunk.role;
    const roleId = role === "male" ? maleVoiceId : role === "female" ? femaleVoiceId : undefined;
    const voice = allVoices.find((item) => item.id === roleId) ?? selectedVoiceInfo;
    if (!voice) return null;
    const fixedPitch = ["saydi", "local", "vieneu"].includes(voice.provider);
    const payload = {
      chapterId: targetChapter, chunkIndex: chunk.chunkIndex, voiceId: voice.id, mode,
      speakingRate: voice.provider === "vieneu" ? 1 : speakingRate, pitch: fixedPitch ? 0 : pitch, volume: 1,
    };
    const queryKey = ttsAudioKey(payload, chunk.text, voice.provider);
    return { chunk, payload, queryKey, audioKey: JSON.stringify(queryKey), settings: audioSettings };
  }

  function chunkRequest(index: number) {
    const chunk = chunks.data?.[index];
    return chunk ? requestFor(chapterId, chunk) : null;
  }

  function trimAudioBuffer(index: number, settings: string) {
    for (const [key, entry] of bufferedAudio.current) {
      if (Math.abs(entry.index - index) <= 2 && (entry.settings === settings || key === activeAudioKey.current)) continue;
      URL.revokeObjectURL(entry.url);
      bufferedAudio.current.delete(key);
    }
    for (const [key, entry] of pendingAudio.current) {
      if (Math.abs(entry.index - index) <= 2 && entry.settings === settings) continue;
      entry.controller.abort();
      pendingAudio.current.delete(key);
    }
    while (bufferedAudio.current.size > 3) {
      const key = [...bufferedAudio.current.keys()].find((value) => value !== activeAudioKey.current);
      if (!key) break;
      URL.revokeObjectURL(bufferedAudio.current.get(key)!.url);
      bufferedAudio.current.delete(key);
    }
  }

  function generateChunk(request: NonNullable<ReturnType<typeof chunkRequest>>) {
    return queryClient.fetchQuery({
      queryKey: request.queryKey,
      queryFn: () => generateTts(request.payload),
      staleTime: Infinity,
      gcTime: ttsAudioCacheTime,
      retry: false,
    });
  }

  async function prefetchChunk(index: number, activeChunkIndex: number, version: number) {
    const request = chunkRequest(index);
    if (!request) return;
    await queryClient.prefetchQuery({
      queryKey: request.queryKey,
      queryFn: () => generateTts(request.payload),
      staleTime: Infinity,
      gcTime: ttsAudioCacheTime,
      retry: false,
    });
    if (version !== settingsVersion.current || activeChunkIndex !== activeIndex.current) return;
    const response = queryClient.getQueryData<TtsGenerateResponse>(request.queryKey);
    if (!response || bufferedAudio.current.has(request.audioKey) || pendingAudio.current.has(request.audioKey)) return;

    const controller = new AbortController();
    pendingAudio.current.set(request.audioKey, { index, settings: request.settings, controller });
    try {
      const audio = await fetch(audioUrl(response.audioUrl), { signal: controller.signal });
      if (!audio.ok) return;
      const blob = await audio.blob();
      if (controller.signal.aborted || version !== settingsVersion.current || activeChunkIndex !== activeIndex.current) return;
      bufferedAudio.current.set(request.audioKey, { index, settings: request.settings, url: URL.createObjectURL(blob) });
      trimAudioBuffer(activeChunkIndex, request.settings);
    } catch {
      // The next chunk can still be streamed from its URL when playback advances.
    } finally {
      if (pendingAudio.current.get(request.audioKey)?.controller === controller) pendingAudio.current.delete(request.audioKey);
    }
  }

  // Runs while the chapter's last chunk plays, so autoplay finds the next chapter ready.
  // Same query keys as the next player's own, which then reuses the result or joins the request.
  async function prefetchNextChapter() {
    if (!nextChapterId || !selectedVoiceInfo || !useTtsSession.getState().running) return;
    const nextChunks = await queryClient.fetchQuery({ queryKey: ["tts-chunks", nextChapterId, mode], queryFn: () => getTtsChunks(nextChapterId, mode), staleTime: 60_000 });
    const request = nextChunks[0] && requestFor(nextChapterId, nextChunks[0]);
    if (!request) return;
    await queryClient.prefetchQuery({
      queryKey: request.queryKey,
      queryFn: () => generateTts(request.payload),
      staleTime: Infinity,
      gcTime: ttsAudioCacheTime,
      retry: false,
    });
  }

  async function prefetchNext(index: number) {
    if (chunks.data && index === chunks.data.length - 1) return prefetchNextChapter();
    const version = settingsVersion.current;
    await Promise.allSettled([
      prefetchChunk(index + 1, index, version),
      prefetchChunk(index + 2, index, version),
    ]);
  }

  async function play(index: number, auto = false) {
    const request = chunkRequest(index);
    if (!request) return;
    useTtsSession.setState({ running: true });
    if (loadedAudioKey.current === request.audioKey && audioRef.current?.src) {
      try { await audioRef.current.play(); } catch (exception) { if (!isPlayInterrupted(exception)) setError(exception instanceof Error ? exception.message : "Không thể phát audio."); }
      return;
    }
    const version = ++playVersion.current;
    const settings = settingsVersion.current;
    setError("");
    setIsGenerating(true);
    try {
      const response = await generateChunk(request);
      if (version !== playVersion.current || settings !== settingsVersion.current) return;
      const audio = audioRef.current;
      if (!audio) return;
      const buffered = bufferedAudio.current.get(request.audioKey);
      if (!buffered) {
        pendingAudio.current.get(request.audioKey)?.controller.abort();
        pendingAudio.current.delete(request.audioKey);
      }
      pendingSeek.current = activeIndex.current < 0 && !auto && index === resume.index ? resume.fraction : 0;
      durationSeconds.current = response.durationMs / 1000;
      activeIndex.current = index;
      activeChunk.current = request.chunk;
      loadedAudioKey.current = request.audioKey;
      activeAudioKey.current = buffered ? request.audioKey : "";
      trimAudioBuffer(index, request.settings);
      setChunkIndex(index);
      useTtsSession.setState({ marks: response.marks ?? [] });
      onChunkChange(request.chunk, { auto });
      audio.src = buffered?.url ?? audioUrl(response.audioUrl);
      audio.volume = volume;
      audio.playbackRate = playbackRate;
      await audio.play();
    } catch (exception) {
      // A pause() or a newer load while play() was pending is the user's own action, not a failure.
      if (version === playVersion.current && !isPlayInterrupted(exception)) {
        useTtsSession.setState({ running: false, speechPlaying: false, autoplayChapterId: "" });
        setError(exception instanceof Error ? exception.message : "Không thể tạo audio.");
      }
    } finally {
      if (version === playVersion.current) setIsGenerating(false);
    }
  }

  function playNext(auto = false) {
    if (auto && !useTtsSession.getState().running) return;
    const next = (activeIndex.current < 0 ? resume.index : activeIndex.current) + 1;
    if (chunks.data?.[next]) void play(next, true);
    else { onChunkChange(null, { auto: true }); onComplete?.(); }
  }

  function playPrevious() {
    void play(Math.max(0, (activeIndex.current < 0 ? resume.index : activeIndex.current) - 1));
  }

  function applyPreset(value: string) {
    const values: Record<string, [number, number]> = { narrator: [0.95, 0], deep: [0.9, -10], soft: [0.95, 5], fantasy: [0.9, -5], romance: [0.95, 3], mystery: [0.85, -8], taothao: [0.85, -8] };
    const [rate, nextPitch] = values[value] ?? values.narrator;
    invalidateSetting();
    setPreset(value);
    setSpeakingRate(rate);
    setPitch(nextPitch);
  }

  function changeProvider(nextProvider: string) {
    invalidateSetting();
    setProvider(nextProvider);
    if (nextProvider === "all" || allVoices.some((voice) => voice.provider === nextProvider && voice.id === savedVoiceId)) return;
    const voice = allVoices.find((voice) => voice.provider === nextProvider);
    if (voice) useReadingPreferences.setState({ ttsVoiceId: voice.id });
  }

  if (!audioReady) return <div className="rounded-xl border border-current/10 p-4 font-sans text-sm opacity-70">Đang tải giọng đọc…</div>;
  if (voices.isError || chunks.isError || !voices.data?.length || !chunks.data?.length) return <div className="rounded-xl border border-current/10 p-4 font-sans text-sm opacity-70">Chưa có giọng đọc khả dụng.</div>;

  return <div className={`tts-player font-sans text-sm ${chunkIndex < 0 && !running ? "player-idle" : ""}`} role="region" aria-label="Trình nghe chương">
    <div className="player-actions">
      <Button variant="outline" size="icon" className="active-player-control" disabled={displayedIndex === 0} aria-label="Đoạn trước" onClick={playPrevious}><Icon name="left" /></Button>
      <Button disabled={isGenerating} onClick={() => {
        if (!liveReading) { void play(displayedIndex); return; }
        const audio = audioRef.current;
        if (audio?.paused) audio.play().catch((exception) => {
          if (!isPlayInterrupted(exception)) setError(exception instanceof Error ? exception.message : "Không thể phát audio.");
        });
        else audio?.pause();
      }}>
        {isGenerating ? "Đang tạo…" : liveReading ? (speechPlaying ? <><Icon name="pause" /> Tạm dừng</> : <><Icon name="play" /> Tiếp tục</>) : <><Icon name="play" /> Nghe chương</>}
      </Button>
      <Button variant="outline" size="icon" className="active-player-control" disabled={displayedIndex >= chunks.data.length - 1} aria-label="Đoạn sau" onClick={() => playNext()}><Icon name="right" /></Button>
      <Button variant="outline" className="active-player-control" disabled={!running} onClick={stop}><Icon name="stop" /> Dừng</Button>
      <span className="voice-caption">{selectedVoiceInfo?.name}</span>
    </div>
    <details className="player-settings" open={settingsOpen} onToggle={(event) => setSettingsOpen(event.currentTarget.open)}><summary onClick={onLayoutChange}>Giọng & tốc độ</summary><div className="settings-body"><div className="settings-grid">
      <select className="rounded-lg border border-current/20 bg-transparent px-2 py-2" aria-label="Nhà cung cấp giọng đọc" value={activeProvider} onChange={(event) => changeProvider(event.target.value)}><option value="all">Tất cả nhà cung cấp</option>{providers.map((value) => <option key={value} value={value}>{providerLabels[value] ?? value} ({allVoices.filter((voice) => voice.provider === value).length})</option>)}</select>
      <select className="rounded-lg border border-current/20 bg-transparent px-2 py-2" aria-label="Giọng đọc" value={selectedVoice} onChange={(event) => { invalidateSetting(); useReadingPreferences.setState({ ttsVoiceId: event.target.value }); }}>{providers.map((value) => { const grouped = visibleVoices.filter((voice) => voice.provider === value); return grouped.length ? <optgroup key={value} label={providerLabels[value] ?? value}>{grouped.map((voice) => <option key={voice.id} value={voice.id}>{voice.name}</option>)}</optgroup> : null; })}</select>
      <fieldset className="col-span-full grid gap-2 rounded-lg border border-border px-3 pb-3">
        <legend className="px-1">Phân vai</legend>
        <label className="flex min-h-10 items-center gap-2">
          <input type="checkbox" checked={Boolean(mode)} onChange={(event) => {
            onLayoutChange?.();
            useReadingPreferences.setState({ ttsDialogue: event.target.checked });
          }} />
          Phân vai tự động
        </label>
        {mode && ([["ttsMaleVoiceId", "Giọng Nam", maleVoiceId], ["ttsFemaleVoiceId", "Giọng Nữ", femaleVoiceId]] as const).map(([key, label, id]) => (
          <label key={key} className="grid min-w-0 gap-1">
            {label}
            <select className="w-full rounded-lg border border-border px-2 py-2" aria-label={label} value={id ?? ""} onChange={(event) => {
              invalidateSetting();
              useReadingPreferences.setState({ [key]: event.target.value });
            }}>
              <option value="">Dùng giọng kể</option>
              {id && !allVoices.some((voice) => voice.id === id) && <option value={id}>Giọng đã lưu hiện không khả dụng</option>}
              {allVoices.map((voice) => <option key={voice.id} value={voice.id}>{voice.name}</option>)}
            </select>
          </label>
        ))}
        {mode && speakers.size > 0 && <details>
          <summary>Chỉnh vai theo nhân vật</summary>
          <div className="grid gap-2">
            {[...speakers].map(([key, speaker]) => <label className="grid gap-1" key={key}>
              {speaker}
              <select className="rounded-lg border border-border px-2 py-2" aria-label={speaker} value={cast.roleFor(speaker) ?? ""} onChange={(event) => {
                invalidateSetting();
                if (!setDialogueRole(bookId, speaker, event.target.value)) setError("Không lưu được vai nhân vật trên trình duyệt này.");
              }}>
                <option value="">Tự động</option>
                <option value="male">Giọng Nam</option>
                <option value="female">Giọng Nữ</option>
                <option value="narrator">Giọng kể</option>
              </select>
            </label>)}
          </div>
        </details>}
      </fieldset>
      <select className="rounded-lg border border-current/20 bg-transparent px-2 py-2" aria-label="Preset giọng" value={preset} onChange={(event) => applyPreset(event.target.value)}><option value="narrator">Narrator</option><option value="deep">Deep male</option><option value="soft">Soft female</option><option value="fantasy">Fantasy</option><option value="romance">Romance</option><option value="mystery">Mystery</option><option value="taothao">Tào Tháo</option></select>
      <label className="flex items-center gap-1">Tốc độ <input aria-label="Tốc độ" type="range" min="0.5" max="2" step="0.1" value={effectiveRate} disabled={isVieNeu} title={isVieNeu ? "VieNeu chưa hỗ trợ tốc độ tổng hợp; dùng Tốc độ phát lại" : undefined} onChange={(event) => { invalidateSetting(); setSpeakingRate(Number(event.target.value)); }} /> {effectiveRate}x</label>
      <label className="flex items-center gap-1">Cao độ <input aria-label="Cao độ" type="range" min="-20" max="20" step="1" value={pitch} disabled={isFixedPitchProvider} title={selectedVoiceInfo?.provider === "saydi" ? "SaydiVoice chưa hỗ trợ cao độ" : selectedVoiceInfo?.provider === "local" ? "Giọng local offline chưa hỗ trợ cao độ" : undefined} onChange={(event) => { invalidateSetting(); setPitch(Number(event.target.value)); }} /> {isFixedPitchProvider ? "Không hỗ trợ" : pitch}</label>
      <label className="flex items-center gap-1">Âm lượng <input aria-label="Âm lượng" type="range" min="0" max="1" step="0.1" value={volume} onChange={(event) => { const next = Number(event.target.value); setVolume(next); if (audioRef.current) audioRef.current.volume = next; }} /> {Math.round(volume * 100)}%</label>
      <label className="flex items-center gap-1">Phát lại <select aria-label="Tốc độ phát lại" className="rounded-lg border border-current/20 bg-transparent px-2 py-1" value={playbackRate} onChange={(event) => { const value = Number(event.target.value); setPlaybackRate(value); if (audioRef.current) audioRef.current.playbackRate = value; }}><option value="0.75">0.75x</option><option value="1">1x</option><option value="1.25">1.25x</option><option value="1.5">1.5x</option></select></label>
      <select className="rounded-lg border border-current/20 bg-transparent px-2 py-2" aria-label="Hiệu ứng chữ chạy theo giọng đọc" value={follow} onChange={(event) => { const option = followOptions.find((item) => item.id === event.target.value); if (option) useReadingPreferences.setState({ follow: option.id }); }}>{followOptions.map((option) => <option key={option.id} value={option.id}>Chữ chạy: {option.name}</option>)}</select>
      <select className="rounded-lg border border-current/20 bg-transparent px-2 py-2" aria-label="Hiệu ứng của chữ đang đọc" value={followFx} disabled={follow === "off" || follow === "chunk"} onChange={(event) => { const option = followFxOptions.find((item) => item.id === event.target.value); if (option) useReadingPreferences.setState({ followFx: option.id }); }}>{followFxOptions.map((option) => <option key={option.id} value={option.id}>Hiệu ứng: {option.name}</option>)}</select>
      <label className="flex items-center gap-1">Lệch nhịp chữ <input aria-label="Lệch nhịp chữ chạy" type="range" min="-1" max="1" step="0.1" value={followLead} disabled={follow === "chunk" || follow === "off"} title="Âm: chữ chạy chậm hơn giọng. Dương: chạy trước giọng." onChange={(event) => useReadingPreferences.setState({ followLead: Number(event.target.value) })} /> {followLead > 0 ? "+" : ""}{followLead.toFixed(1)}s</label>
    </div><button className="settings-close" onClick={() => { onLayoutChange?.(); setSettingsOpen(false); }}>Đóng cài đặt giọng</button></div></details>
    {error && <p className="mt-3 text-sm error-message" role="alert">{error}</p>}
    {voices.data.length === 1 && voices.data[0].provider === "mock" && <p className="player-chunk-status mt-3 text-xs opacity-60">Đang dùng voice demo. Chạy lại reader.ps1 để dùng Edge-TTS miễn phí.</p>}
    <audio ref={audioRef} className="mt-3 w-full" controls onLoadedMetadata={restoreAudioPosition} onCanPlay={restoreAudioPosition} onPlay={(event) => { if (!event.currentTarget.paused) useTtsSession.setState({ running: true }); }} onPlaying={() => { useTtsSession.setState({ speechPlaying: true }); void prefetchNext(activeIndex.current).catch(() => undefined); }} onPause={() => useTtsSession.setState({ speechPlaying: false })} onWaiting={() => useTtsSession.setState({ speechPlaying: false })} onError={() => useTtsSession.setState({ speechPlaying: false })} onEnded={() => { useTtsSession.setState({ speechPlaying: false }); playNext(true); }} onVolumeChange={(event) => setVolume(event.currentTarget.volume)} />
    <p className="player-chunk-status mt-2 text-muted">Đoạn {displayedIndex + 1}/{chunks.data.length} · Tự đọc chương kế tiếp đến khi bấm Dừng.</p>
  </div>;
}
