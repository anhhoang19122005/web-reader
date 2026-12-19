"use server";

import { headers } from "next/headers";
import { redirect } from "next/navigation";
import { accountAPI } from "@/lib/account-api";

export async function addAccount(form: FormData) {
  if ((await headers()).get("X-Reader-Account") !== "reader") redirect("/account");
  const response = await accountAPI("accounts", "reader", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ username: form.get("username"), password: form.get("password") }),
  });
  if (response?.ok) redirect("/account?result=created");
  const status = response?.status;
  redirect(`/account?result=${status === 409 ? "exists" : status === 400 ? "invalid" : "offline"}`);
}
