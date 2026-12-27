import { resolve } from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'
import pkg from './package.json' with { type: 'json' }

export default defineConfig({
  plugins: [tailwindcss()],
  publicDir: '../../../web/public',
  resolve: {
    alias: { '@': resolve(import.meta.dirname, '../../../web/src') },
    dedupe: [...Object.keys(pkg.dependencies), 'tailwindcss'],
  },
  build: {
    outDir: '../../public',
    emptyOutDir: true,
    manifest: 'build/manifest.json',
    cssCodeSplit: false,
    rolldownOptions: {
      onwarn(warning, warn) {
        if (warning.code !== 'MODULE_LEVEL_DIRECTIVE' || !warning.message.includes('use client')) warn(warning)
      },
      input: 'app.tsx',
      output: {
        entryFileNames: 'build/app.js',
        assetFileNames: 'build/app.[ext]',
      },
    },
  },
})
