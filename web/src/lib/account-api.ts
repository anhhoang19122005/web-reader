export async function accountAPI(path: "authenticate" | "accounts", username: string, init?: RequestInit) {
  const base = process.env.API_INTERNAL_URL;
  const token = process.env.API_ACCESS_TOKEN;
  if (!base || !token) return null;
  const headers = new Headers(init?.headers);
  headers.set("X-Reader-Token", token);
  headers.set("X-Reader-Account", username);
  return fetch(`${base.replace(/\/$/, "")}/reader/${path}`, {
    ...init, headers, cache: "no-store", redirect: "error", signal: AbortSignal.timeout(8000),
  }).catch(() => null);
}
