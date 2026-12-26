/** @jsxRuntime classic */
/** @jsx element */
const element = (tag: string, _: null, ...children: readonly unknown[]) => [tag, ...children];

export const priceTag = (amount: number) => <strong>{amount}</strong>;
