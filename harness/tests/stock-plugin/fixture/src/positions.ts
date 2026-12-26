#!/usr/bin/env node
/* The first statement
   follows this text */ import { expect } from 'vitest';

type Row = {
  name: string;
  size: number;
};

export function assertRow(row: Row): void {
  const limit = 10;

  if (row.size > limit) {
    expect(row.name + '!', 'a large row').toBe('expected');
  }
}

export const readName = (row: Row | undefined): string => {
  const first = 1; const found = (row as Row).name;
  return `${first}${found}`;
};
