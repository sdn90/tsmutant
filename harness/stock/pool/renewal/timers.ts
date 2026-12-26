const names = ['setTimeout', 'setInterval', 'setImmediate'] as const;
const { clearTimeout, clearImmediate } = globalThis;
const started = new Set<NodeJS.Timeout | NodeJS.Immediate>();

for (const name of names) {
  const start = globalThis[name];
  const startAndRemember = new Proxy(start, {
    apply(target, self, input) {
      const timer = Reflect.apply(target, self, input);
      started.add(timer);
      return timer;
    },
  });
  Object.defineProperty(globalThis, name, {
    ...Reflect.getOwnPropertyDescriptor(globalThis, name),
    value: startAndRemember,
  });
}

export function stopTimers(): void {
  for (const timer of started) {
    if ('refresh' in timer) clearTimeout(timer);
    else clearImmediate(timer);
  }
  started.clear();
}
