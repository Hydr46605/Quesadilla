import { defineConfig } from 'astro/config';
import { fileURLToPath } from 'node:url';

export default defineConfig({
  base: process.env.SITE_BASE || '/',
  devToolbar: { enabled: false },
  vite: {
    server: {
      fs: { allow: ['./', fileURLToPath(new URL('../assets/brand/', import.meta.url))] },
    },
  },
});
