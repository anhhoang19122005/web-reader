import { createHash, createHmac, timingSafeEqual } from "node:crypto";
import type { NextRequest } from "next/server";

export const readerSessionCookie = "gac-sach-session";
export const readerSessionAge = 7 * 24 * 60 * 60;

const hash = (value: string) => createHash("sha256").update(value).digest();
const equal = (actual: string, expected: string) => timingSafeEqual(hash(actual), hash(expected));
export const readerName = /^[a-z0-9][a-z0-9_-]{2,31}$/;
const sessionKey = () => process.env.API_ACCESS_TOKEN || (process.env.API_INTERNAL_URL ? undefined : process.env.READER_WEB_PASSWORD);
const sign = (payload: string, key: string) =>
  createHmac("sha256", key).update(`gac-sach-session:${payload}`).digest("base64url");

export function matchesAdminPassword(input: string): boolean {
  const password = process.env.READER_WEB_PASSWORD;
  return !!password && equal(input, password);
}

export function createReaderSession(username: string): string | null {
  const key = sessionKey();
  if (!key || !readerName.test(username)) return null;
  const expires = String(Math.floor(Date.now() / 1000) + readerSessionAge);
  const payload = `${username}.${expires}`;
  return `${payload}.${sign(payload, key)}`;
}

export function readReaderSession(value = ""): string | null {
  const key = sessionKey();
  const token = /^([a-z0-9][a-z0-9_-]{2,31})\.(\d{1,12})\.([\w-]{43})$/.exec(value);
  if (!key || !token || Number(token[2]) <= Date.now() / 1000) return null;
  return equal(token[3], sign(`${token[1]}.${token[2]}`, key)) ? token[1] : null;
}

export function isReaderPage(path: string): boolean {
  return /^\/(?:$|(?:library|reader|offline|account)(?:\/|$))/.test(path);
}

export function readerDestination(input: unknown): string {
  if (typeof input !== "string" || !isReaderPage(input.split(/[?#]/, 1)[0])) return "/library";
  const base = "https://reader.invalid";
  const url = new URL(input, base);
  return url.origin === base && isReaderPage(url.pathname) ? url.pathname + url.search + url.hash : "/library";
}

export function canUseSession(request: NextRequest): boolean {
  if (["GET", "HEAD", "OPTIONS"].includes(request.method)) return true;
  const site = request.headers.get("sec-fetch-site");
  if (site) return site === "same-origin";
  const host = request.headers.get("x-forwarded-host") ?? request.headers.get("host");
  const origin = request.headers.get("origin");
  return !!host && (origin === `https://${host}` || origin === `http://${host}`);
}

export function authorizedReader(request: NextRequest): string | null {
  const password = process.env.READER_WEB_PASSWORD;
  if (!password || !sessionKey()) return process.env.API_INTERNAL_URL ? null : "reader";
  const session = request.cookies.get(readerSessionCookie)?.value;
  if (session) return canUseSession(request) ? readReaderSession(session) : null;
  if (!request.nextUrl.pathname.startsWith("/api/")) return null;
  const expected = `Basic ${Buffer.from(`reader:${password}`).toString("base64")}`;
  return equal(request.headers.get("authorization") ?? "", expected) ? "reader" : null;
}

export function privateAccess(request: NextRequest): Response | null {
  if (authorizedReader(request)) return null;
  if (!process.env.READER_WEB_PASSWORD || !sessionKey()) {
    return new Response("Chưa cấu hình đăng nhập.", { status: 503, headers: { "Cache-Control": "no-store" } });
  }
  const headers = new Headers({ "Cache-Control": "no-store" });
  if (request.nextUrl.pathname.startsWith("/api/")) headers.set("WWW-Authenticate", 'Basic realm="Novel Reader", charset="UTF-8"');
  return new Response("Vui lòng đăng nhập.", { status: 401, headers });
}
