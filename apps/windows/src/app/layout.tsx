import type { ReactNode } from "react";
import { fonts } from "./fonts";
import "./globals.css";

export const metadata = { title: "Kural" };

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" className={fonts} suppressHydrationWarning>
      <body>{children}</body>
    </html>
  );
}
