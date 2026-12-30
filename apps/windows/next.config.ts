import type { NextConfig } from "next";

/** Only files, because Tauri shows them without a server. */
const config: NextConfig = {
  output: "export",
  devIndicators: false,
  // `pnpm check` does this.
  typescript: { ignoreBuildErrors: true },
};

export default config;
