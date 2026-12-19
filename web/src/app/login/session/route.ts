import type { NextRequest } from "next/server";
import { NextResponse } from "next/server";
import { accountAPI } from "@/lib/account-api";
import { canUseSession, createReaderSession, matchesAdminPassword, readerDestination, readerName, readerSessionAge, readerSessionCookie } from "@/lib/private-access";

export async function POST(request: NextRequest) {
  if (!canUseSession(request)) return new Response(null, { status: 403 });
  if (!request.headers.get("content-type")?.startsWith("application/x-www-form-urlencoded")) {
    return new Response(null, { status: 415 });
  }
  const stream = request.body?.getReader();
  const decoder = new TextDecoder();
  let body = "";
  let length = 0;
  if (stream) {
    while (true) {
      const { done, value } = await stream.read();
      if (done) break;
      length += value.byteLength;
      if (length > 8192) {
        await stream.cancel();
        return new Response(null, { status: 413 });
      }
      body += decoder.decode(value, { stream: true });
    }
    body += decoder.decode();
  }
  const form = new URLSearchParams(body);
  const username = (form.get("username") ?? "").trim().toLowerCase();
  const password = form.get("password") ?? "";
  const next = readerDestination(form.get("next"));
  let valid = false;
  if (readerName.test(username) && password && Buffer.byteLength(password) <= 72) {
    valid = username === "reader" ? matchesAdminPassword(password) : !!(await accountAPI("authenticate", "reader", {
      method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ username, password }),
    }))?.ok;
  }
  const session = valid && createReaderSession(username);
  const destination = session ? next : `/login?${new URLSearchParams({ next, invalid: "1" })}`;
  const response = new NextResponse(null, { status: 303, headers: { Location: destination, "Cache-Control": "no-store" } });
  if (session) response.cookies.set(readerSessionCookie, session, {
    httpOnly: true, secure: process.env.NODE_ENV === "production", sameSite: "lax", path: "/", maxAge: readerSessionAge,
  });
  return response;
}
