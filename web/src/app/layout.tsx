import localFont from "next/font/local";
import { headers } from "next/headers";
import type { Metadata, Viewport } from "next";
import { preferenceStorage, readerStorage } from "@/lib/account-storage";
import { readerName } from "@/lib/private-access";
import { Providers } from "./providers";
import "./globals.css";
import "./scenery-motion.css";
import "./interface.css";

const readerSerif = localFont({ src: "./fonts/SourceSerif4Variable-Roman.ttf", variable: "--font-reader-serif", display: "swap", weight: "200 900" });
export const viewport: Viewport = { themeColor: "#f4efe7" };

export const metadata: Metadata = {
  title: { default: "Gác Sách", template: "%s · Gác Sách" },
  appleWebApp: { capable: true, title: "Gác Sách" },
  description: "Đọc EPUB và PDF với tiếng nói tiếng Việt.",
};

export default async function RootLayout({ children }: LayoutProps<"/">) {
  const name = (await headers()).get("X-Reader-Account") ?? "";
  const account = readerName.test(name) ? name : "reader";
  const preferencesKey = JSON.stringify(readerStorage(preferenceStorage, account));
  return (
    <html lang="vi" data-reader-account={account} suppressHydrationWarning className={`h-full antialiased ${readerSerif.variable}`}>
      <head><script dangerouslySetInnerHTML={{ __html: `try{const t=JSON.parse(localStorage.getItem(${preferencesKey})||"null")?.state?.theme;const c={light:"#f5f7f3",sepia:"#f4efe7",dark:"#151d18",forest:"#18251e",ocean:"#edf4f7",sakura:"#faf0f3",sunset:"#292126",thanhlong:"#0e1f1d",bachho:"#f1efe9",chutuoc:"#200f0d",huyenvu:"#0b1220",hondon:"#17121f",cungky:"#14161f",daongot:"#1b1a14",thaothiet:"#1a1512",rungsuong:"#121a15",hoguong:"#0f1a24",bienbinhminh:"#1a130e",cucquang:"#0b1618",nganha:"#0a0d14",tinhvan:"#0f0d16"};if(Object.hasOwn(c,t)){document.documentElement.dataset.theme=t;document.querySelector('meta[name="theme-color"]')?.setAttribute("content",c[t])}}catch{}` }} /></head>
      <body className="min-h-full flex flex-col">
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
