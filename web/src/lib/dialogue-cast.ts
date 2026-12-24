import { useSyncExternalStore } from "react";
import { readerStorage } from "./account-storage";

type RoleOverride = "narrator" | "male" | "female";
const changeEvent = "gac-sach-dialogue-cast";

function subscribe(listener: () => void) {
  window.addEventListener(changeEvent, listener);
  window.addEventListener("storage", listener);
  return () => {
    window.removeEventListener(changeEvent, listener);
    window.removeEventListener("storage", listener);
  };
}

const storageKey = (bookId: string) => readerStorage(`dialogue-cast:${bookId}`);
const speakerKey = (speaker: string) => speaker.normalize("NFC").toLowerCase();

function readCast(bookId: string) {
  try { return localStorage.getItem(storageKey(bookId)) ?? "{}"; }
  catch { return "{}"; }
}

function parseCast(raw: string): Map<string, RoleOverride> {
  try {
    return new Map(Object.entries(JSON.parse(raw)).flatMap(([name, value]) =>
      value === "male" || value === "female" || value === "narrator" ? [[name, value]] : []));
  } catch { return new Map(); }
}

export function useDialogueCast(bookId: string) {
  const raw = useSyncExternalStore(subscribe, () => readCast(bookId), () => "{}");
  const cast = parseCast(raw);
  return { raw, roleFor: (name: string) => cast.get(speakerKey(name)) };
}

export function setDialogueRole(bookId: string, speaker: string, role: string) {
  const cast = parseCast(readCast(bookId));
  if (role === "male" || role === "female" || role === "narrator") cast.set(speakerKey(speaker), role);
  else cast.delete(speakerKey(speaker));
  try {
    localStorage.setItem(storageKey(bookId), JSON.stringify(Object.fromEntries(cast)));
    window.dispatchEvent(new Event(changeEvent));
  } catch { return false; }
  return true;
}
