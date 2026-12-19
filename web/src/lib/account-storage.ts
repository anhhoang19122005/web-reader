export const preferenceStorage = "gac-sach-preferences";
export const progressStorage = "gac-sach-offline-progress";
export const contentCache = "gac-sach-content-v1";

export function browserReader(): string {
  return typeof document === "undefined" ? "reader" : document.documentElement.dataset.readerAccount || "reader";
}

export function readerStorage(name: string, username = browserReader()): string {
  return username === "reader" ? name : `${name}:${username}`;
}
