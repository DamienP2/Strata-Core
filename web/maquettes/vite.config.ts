// Les maquettes faites avec les vrais composants : vite build --config maquettes/vite.config.ts, la page
// choisie par MAQUETTE (source par défaut, ia). Voir docs/maquettes/build-source-app.mjs et build-ia.mjs.
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const page = process.env.MAQUETTE ?? 'source';

export default defineConfig({
  root: import.meta.dirname,
  base: './',
  plugins: [react()],
  resolve: { dedupe: ['react', 'react-dom', 'zustand', 'lucide-react'] },
  build: { outDir: process.env.MAQUETTE_OUT ?? 'dist', emptyOutDir: true, assetsInlineLimit: 100_000_000, cssCodeSplit: false, rollupOptions: { input: `${page}.html`, output: { codeSplitting: false } } },
});
