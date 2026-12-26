test('a module loads again after a reset', async () => {
  const first = await import('../src/lib/greeting');
  vi.resetModules();
  const second = await import('../src/lib/greeting');
  expect(second.greeting).not.toBe(first.greeting);
  expect(second.greeting('Ada')).toBe('hello, Ada');
});
