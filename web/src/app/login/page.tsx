import type { Metadata } from "next";
import Image from "next/image";
import { Icon } from "@/components/Icon";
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
    <main className={styles.page}>
      <div className={styles.cover}>
        <Image src={forest} alt="" fill sizes="(max-width: 760px) 100vw, 54vw" className={styles.photo} loading="eager" fetchPriority="high" />
        <div className={styles.wordmark}>
          <Icon name="book" />
          <span>Gác Sách</span>
        </div>
      </div>
      <section className={styles.panel} aria-labelledby="login-title">
        <div className={styles.content}>
          <h1 id="login-title">Chào mừng<br className={styles.break} /> trở lại.</h1>
          <p className={styles.intro}>Đăng nhập để mở thư viện và đọc tiếp.</p>
          <LoginForm next={readerDestination(next)} error={invalid === "1"} />
        </div>
      </section>
    </main>
  );
}
