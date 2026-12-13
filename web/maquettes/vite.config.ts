// La maquette de la fenêtre source : vite build --config maquettes/vite.config.ts (voir docs/maquettes/build-source-app.mjs).
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  root: import.meta.dirname,
  base: './',
  plugins: [react()],
  resolve: { dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'] },
  build: { outDir: process.env.MAQUETTE_OUT ?? 'dist', emptyOutDir: true, assetsInlineLimit: 100_000_000, cssCodeSplit: false, rollupOptions: { input: 'source.html', output: { codeSplitting: false } } },
});
