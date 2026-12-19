import type { Metadata } from "next";
import { headers } from "next/headers";
import Link from "next/link";
import { accountAPI } from "@/lib/account-api";
import { addAccount } from "./actions";

export const metadata: Metadata = { title: "Tài khoản" };

const messages = {
  created: "Đã tạo tài khoản.",
  exists: "Tên đăng nhập đã được dùng.",
  invalid: "Kiểm tra tên đăng nhập và độ dài mật khẩu.",
  offline: "Không thể kết nối tới máy chủ tài khoản.",
} as const;

export default async function AccountPage({ searchParams }: PageProps<"/account">) {
  const username = (await headers()).get("X-Reader-Account") ?? "";
  const response = username === "reader" && await accountAPI("accounts", username);
  const accounts = response && response.ok ? await response.json() as { username: string }[] : null;
  const { result } = await searchParams;
  const message = typeof result === "string" && Object.hasOwn(messages, result)
    ? messages[result as keyof typeof messages] : null;

  return (
    <main className="app-surface min-h-screen">
      <header className="site-header"><Link className="wordmark" href="/library">Gác Sách</Link></header>
      <div className="mx-auto max-w-xl px-6 py-10">
        <h1 className="section-title">Tài khoản</h1>
        <div className="mt-5 flex flex-wrap items-center justify-between gap-4">
          <p><strong>{username}</strong>{username === "reader" ? " · Admin" : ""}</p>
          <form method="post" action="/account/signout">
            <button type="submit" className="rounded-lg border border-[var(--line)] px-4 py-2">Đăng xuất</button>
          </form>
        </div>
        {accounts && (
          <section className="mt-8 border-t border-[var(--line)] pt-6" aria-labelledby="accounts-heading">
            <h2 id="accounts-heading" className="text-xl font-semibold">Quản lý tài khoản</h2>
            <ul className="my-4 divide-y divide-[var(--line)]">
              {accounts.map((account) => <li key={account.username} className="py-2">{account.username}{account.username === "reader" ? " · Admin" : ""}</li>)}
            </ul>
            <form action={addAccount} className="grid gap-4">
              <label className="grid gap-2">Tên đăng nhập mới
                <input name="username" required minLength={3} maxLength={32} pattern="[a-zA-Z0-9][a-zA-Z0-9_\-]{2,31}" autoCapitalize="none"
                  spellCheck={false} className="rounded-lg border border-[var(--line)] bg-[var(--surface)] px-3 py-2" />
              </label>
              <label className="grid gap-2">Mật khẩu mới
                <input name="password" type="password" required minLength={10} maxLength={72} autoComplete="new-password"
                  className="rounded-lg border border-[var(--line)] bg-[var(--surface)] px-3 py-2" />
              </label>
              {message && <p role="status">{message}</p>}
              <button type="submit" className="primary-button justify-self-start">Tạo tài khoản</button>
            </form>
          </section>
        )}
        {username === "reader" && response && !accounts && <p className="error-message mt-6" role="alert">Không tải được danh sách tài khoản.</p>}
      </div>
    </main>
  );
}
