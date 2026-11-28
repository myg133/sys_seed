import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

/** 指向 workspace 包的源码，开发时无需先构建。 */
const workspacePackage = (name: string): string =>
  fileURLToPath(new URL(`../../packages/${name}/src/index.ts`, import.meta.url));

export default defineConfig({
  plugins: [svelte()],
  resolve: {
    // ⚠️ 数组形态 + **样式表排在包入口之前**。
    // Vite 的 alias 是「按出现顺序、命中即替换」：若 `@base/ui` 在前，
    // `@base/ui/tokens.css` 会被替换成 `src/index.ts/tokens.css` → ENOTDIR。
    alias: [
      {
        find: /^@base\/ui\/tokens\.css$/,
        replacement: fileURLToPath(new URL('../../packages/ui/src/tokens.css', import.meta.url)),
      },
      {
        find: /^@base\/ui\/proto\.css$/,
        replacement: fileURLToPath(new URL('../../packages/ui/src/proto.css', import.meta.url)),
      },
      { find: '@base/auth', replacement: workspacePackage('auth') },
      { find: '@base/hooks', replacement: workspacePackage('hooks') },
      { find: '@base/i18n', replacement: workspacePackage('i18n') },
      { find: '@base/schema', replacement: workspacePackage('schema') },
      { find: '@base/sdk', replacement: workspacePackage('sdk') },
      { find: '@base/theme', replacement: workspacePackage('theme') },
      { find: '@base/ui', replacement: workspacePackage('ui') },
    ],
  },
  server: {
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    // 开发形态同源：页面在 5173、接口在 8080 —— 用 Vite 代理而不是 CORS
    // （本仓没有 CORS 层；浏览器只看到同源请求）。
    proxy: {
      '/api': 'http://127.0.0.1:8080',
    },
  },
  preview: {
    host: '127.0.0.1',
    port: 4173,
    strictPort: true,
    proxy: {
      '/api': 'http://127.0.0.1:8080',
    },
  },
});
