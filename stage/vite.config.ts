import {defineConfig} from 'vite';

// The stage page, built apart from the React app: `npm run stage:build`
// writes stage/dist, which the host serves under /stage/ (relative asset
// paths, so any mount point works). `npm run stage:dev` serves it on its
// own port with `?demo=<name>`.
export default defineConfig({
  base: './',
  clearScreen: false,
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2020',
    assetsInlineLimit: 0,
    reportCompressedSize: true,
  },
  server: {
    port: 1430,
    strictPort: true,
  },
});
