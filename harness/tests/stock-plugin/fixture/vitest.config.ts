import react from '@vitejs/plugin-react';
import tsconfigPaths from 'vite-tsconfig-paths';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react(), tsconfigPaths()],
  resolve: { alias: { '@': new URL('./src', import.meta.url).pathname } },
  define: { __RATE__: '3' },
  test: {
    globals: true,
    include: ['tests/*.test.{ts,tsx}'],
    environment: 'happy-dom',
    setupFiles: ['./tests/setup.ts'],
    globalSetup: ['./tests/global-setup.ts'],
    css: true,
    env: { VITE_GREETING: 'hello' },
  },
});
