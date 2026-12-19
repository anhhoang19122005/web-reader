import { NextResponse, type NextRequest } from "next/server";
import { canUseSession, readerSessionCookie } from "@/lib/private-access";

export function POST(request: NextRequest) {
  if (!canUseSession(request)) return new Response(null, { status: 403 });
  const response = new NextResponse(null, { status: 303, headers: { Location: "/login", "Cache-Control": "no-store" } });
  response.cookies.delete(readerSessionCookie);
  return response;
}
