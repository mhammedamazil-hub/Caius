import type { Metadata, Viewport } from "next";
import type { ReactNode } from "react";

export const metadata: Metadata = {
  title: "Caius",
  description: "One assistant for chat and code. The interface is written in Rust and runs as WebAssembly.",
  icons: { icon: "/caius/icon.svg" },
};

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  themeColor: [
    { media: "(prefers-color-scheme: light)", color: "#fdfdfe" },
    { media: "(prefers-color-scheme: dark)", color: "#131314" },
  ],
};

export default function RootLayout({ children }: { children: ReactNode }) {
  // boot.js sets data-theme on <html>, which React must leave alone.
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        {/* The same stylesheet the desktop app loads, built by `cargo xtask ui`. */}
        {/* eslint-disable-next-line @next/next/no-css-tags */}
        <link rel="stylesheet" href="/caius/style.css" />
        <link rel="preload" href="/caius/fonts/google-sans.woff2" as="font" type="font/woff2" crossOrigin="anonymous" />
      </head>
      <body>{children}</body>
    </html>
  );
}
