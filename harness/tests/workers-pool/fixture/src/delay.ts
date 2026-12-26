export const delayed = (value: number): Promise<number> =>
  new Promise((resolve) => setTimeout(() => resolve(value + 1), 5));
