declare module 'virtual:build-info' {
  export const buildInfo: { version: string; date: string; commit: string | null }
}
