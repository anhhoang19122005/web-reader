import assert from "node:assert/strict";
import test from "node:test";
import { NextRequest } from "next/server.js";
import { authorizedReader, createReaderSession, matchesAdminPassword, privateAccess, readerDestination, readerSessionAge, readerSessionCookie } from "../src/lib/private-access.ts";

test("private access accepts valid sessions and Basic clients", (t) => {
  const password = "reader-local-test";
  delete process.env.READER_WEB_PUBLIC;
  process.env.READER_WEB_PASSWORD = password;
  const now = Date.now();
  const clock = t.mock.method(Date, "now", () => now);
  const access = (session, init) => {
    const headers = new Headers(init?.headers);
    if (session) headers.set("cookie", `${readerSessionCookie}=${session}`);
    return privateAccess(new NextRequest("https://reader.test/api/books", { ...init, headers }))?.status ?? 200;
  };

  assert.equal(matchesAdminPassword("wrong"), false);
  assert.equal(matchesAdminPassword(password), true);
  assert.equal(createReaderSession("bad name"), null);
  const session = createReaderSession("reader");
  const memberSession = createReaderSession("member");
  assert.ok(session);
  assert.equal(access(), 401);
  assert.equal(access(session), 200);
  assert.equal(authorizedReader(new NextRequest("https://reader.test/api/books", {
    headers: { cookie: `${readerSessionCookie}=${memberSession}` },
  })), "member");
  assert.equal(access(memberSession.replace("member.", "reader.")), 401);
  assert.equal(access(`${session}a`), 401);
  assert.equal(access(session, { method: "POST", headers: { "sec-fetch-site": "same-site" } }), 401);
  assert.equal(access(session, { method: "POST", headers: { "sec-fetch-site": "same-origin" } }), 200);
  assert.equal(access(null, { headers: { authorization: `Basic ${Buffer.from(`reader:${password}`).toString("base64")}` } }), 200);
  assert.equal(authorizedReader(new NextRequest("https://reader.test/library", {
    headers: { authorization: `Basic ${Buffer.from(`reader:${password}`).toString("base64")}` },
  })), null);
  clock.mock.mockImplementation(() => now + readerSessionAge * 1000);
  assert.equal(access(session), 401);

  process.env.READER_WEB_PUBLIC = "true";
  assert.equal(access(), 401);
  delete process.env.READER_WEB_PUBLIC;
  delete process.env.READER_WEB_PASSWORD;
  process.env.API_INTERNAL_URL = "https://api.test";
  assert.equal(access(), 503);
  delete process.env.API_INTERNAL_URL;
});

test("the login return destination stays inside Reader", () => {
  assert.equal(readerDestination("/reader/book/chapter?position=42"), "/reader/book/chapter?position=42");
  for (const input of ["https://outside.test", "//outside.test", "/library/../login", "/reader/%2e%2e//outside.test", "/api/books"]) {
    assert.equal(readerDestination(input), "/library");
  }
});
