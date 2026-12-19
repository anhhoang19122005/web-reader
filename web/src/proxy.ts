import { NextResponse, type NextRequest } from "next/server";
import { authorizedReader, isReaderPage, privateAccess } from "./lib/private-access";

function redirectPrivate(request: NextRequest, path: string) {
  return NextResponse.redirect(new URL(path, request.url), { headers: { "Cache-Control": "no-store" } });
}

export function proxy(request: NextRequest) {
  const { pathname, search } = request.nextUrl;
  const denied = privateAccess(request);
  const isRead = request.method === "GET" || request.method === "HEAD";

  if ((pathname === "/login" || (pathname === "/login/session" && request.method === "POST")) && denied?.status !== 503) {
    if (!denied && isRead) return redirectPrivate(request, "/library");
    const headers = new Headers(request.headers);
    headers.delete("X-Reader-Account");
    return NextResponse.next({ request: { headers } });
  }

  if (denied?.status === 401 && isRead && isReaderPage(pathname)) {
    const params = new URLSearchParams();
    if (pathname !== "/library" || search) params.set("next", pathname + search);
    return redirectPrivate(request, params.size ? `/login?${params}` : "/login");
  }
  if (denied) return denied;
  const headers = new Headers(request.headers);
  headers.set("X-Reader-Account", authorizedReader(request)!);
  return NextResponse.next({
    request: { headers },
    headers: pathname === "/offline" ? { "X-Reader-Account": headers.get("X-Reader-Account")! } : undefined,
  });
}

export const config = { matcher: ["/((?!_next/static|_next/image|favicon.ico).*)"] };
