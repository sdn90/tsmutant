declare module 'virtual:tsmutant/build' {
  export const build: import('../../build/manifest.ts').BuildKind;
  export const highestMutant: number;
}
