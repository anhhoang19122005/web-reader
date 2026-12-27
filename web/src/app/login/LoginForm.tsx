"use client";

import { useState } from "react";
import { Icon } from "@/components/Icon";
import styles from "./login.module.css";

export function LoginForm({ next, error }: { next: string; error: boolean }) {
  const [pending, setPending] = useState(false);
  const [showPassword, setShowPassword] = useState(false);

  return (
    <form method="post" action="/login/session" onSubmit={() => setPending(true)} className={styles.form}>
      <input type="hidden" name="next" value={next} />
      <div className={styles.field}>
        <label htmlFor="reader-username">Tên đăng nhập</label>
        <input id="reader-username" name="username" autoComplete="username" autoCapitalize="none" spellCheck={false}
          required maxLength={32} aria-invalid={error} aria-describedby={error ? "login-error" : undefined} />
      </div>
      <div className={styles.field}>
        <label htmlFor="reader-password">Mật khẩu</label>
        <div className={styles.password}>
          <input id="reader-password" name="password" type={showPassword ? "text" : "password"} autoComplete="current-password"
            autoCapitalize="none" spellCheck={false} required aria-invalid={!!error} aria-describedby={error ? "login-error" : undefined} />
          <button type="button" aria-controls="reader-password" aria-label={showPassword ? "Ẩn mật khẩu" : "Hiện mật khẩu"}
            onClick={() => setShowPassword(!showPassword)}>
            <Icon name={showPassword ? "eyeOff" : "eye"} />
          </button>
        </div>
      </div>
      {error && <p id="login-error" className={`error-message ${styles.error}`} role="alert">Tên đăng nhập hoặc mật khẩu không đúng.</p>}
      <button type="submit" className={`primary-button ${styles.submit}`} disabled={pending}>
        {pending ? "Đang đăng nhập…" : "Đăng nhập"}
      </button>
    </form>
  );
}
