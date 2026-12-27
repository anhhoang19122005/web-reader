import type { Metadata } from "next";
import Image from "next/image";
import { readerDestination } from "@/lib/private-access";
import forest from "../../../public/scenery/rungsuong.webp";
import { LoginForm } from "./LoginForm";
import styles from "./login.module.css";

export const metadata: Metadata = {
  title: "Đăng nhập",
  robots: { index: false, follow: false },
};

export default async function LoginPage({ searchParams }: PageProps<"/login">) {
  const { next, invalid } = await searchParams;
  return (
    <div className={styles.page}>
      <header className="site-header"><span className="wordmark">Gác Sách</span></header>
      <main className={styles.layout}>
        <section aria-labelledby="login-title">
          <h1 id="login-title" className="section-title">Đăng nhập</h1>
          <p className={`text-muted ${styles.intro}`}>Dùng tài khoản do quản trị viên cấp.</p>
          <LoginForm next={readerDestination(next)} error={invalid === "1"} />
        </section>
        <div className={styles.cover}>
          <Image src={forest} alt="" fill sizes="(min-width: 721px) 320px, 1px" className={styles.photo} />
        </div>
      </main>
    </div>
  );
}
