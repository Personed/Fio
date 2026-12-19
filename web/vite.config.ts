import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const apiProxyTarget = process.env.FIO_API_PROXY_TARGET ?? 'http://127.0.0.1:4100';

export default defineConfig({
  plugins: [react()],
  server: {
    port: 4300,
    proxy: {
      '/v1': apiProxyTarget,
      '/health': apiProxyTarget,
    },
  },
});
