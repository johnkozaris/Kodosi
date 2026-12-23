import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { keycloakify } from "keycloakify/vite-plugin";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [
    react(),
    tailwindcss(),
    keycloakify({
      themeName: "kodosi",
      accountThemeImplementation: "Single-Page",
      keycloakVersionTargets: { "22-to-25": false, "all-other-versions": true },
      environmentVariables: [
        { name: "KODOSI_TERMS_URL", default: "" },
        { name: "KODOSI_PRIVACY_URL", default: "" },
      ],
    }),
  ],
  build: { license: { fileName: "licenses.md" } },
  server: {
    port: Number(process.env.KODOSI_SIGN_IN_PORT ?? 3184),
    fs: { strict: "extended", allow: [] },
  },
});
