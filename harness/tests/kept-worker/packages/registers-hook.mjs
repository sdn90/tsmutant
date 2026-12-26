export const cleanups = [];

globalThis.afterEach(() => {
  document.body.innerHTML = '';
  cleanups.push('clean');
});
