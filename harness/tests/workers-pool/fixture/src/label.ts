import { currency } from './currency';

export const label = (count: number): string => `${count} ${currency()}`;
