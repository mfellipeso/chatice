import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// The app is built into the Go module (src/internal/web/dist) and embedded in the binary.
// In development, Vite serves the app and forwards the API to the Go server.
export default defineConfig({
  plugins: [react()],
  build: { outDir: '../src/internal/web/dist', emptyOutDir: true },
  server: { proxy: { '/api': 'http://127.0.0.1:3000' } },
})
