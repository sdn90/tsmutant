import { act, fireEvent, render, screen } from '@testing-library/react';
import { createElement, useEffect, useId, useState } from 'react';
import { expect, inject, it } from 'vitest';

function Counter() {
  const id = useId();
  const [count, setCount] = useState(0);
  useEffect(() => {
    document.title = `count ${count}`;
  }, [count]);
  return createElement('button', { id, onClick: () => setCount(count + 1) }, `count ${count}`);
}

export function testReact(): void {
  it('renders on the page of this run', async ({ task }) => {
    render(createElement(Counter));
    const button = screen.getByRole('button');
    Object.assign(task.meta, { id: button.id });
    fireEvent.click(button);
    await act(async () => {});
    expect(button.textContent).toBe('count 1');
    expect(document.title).toBe('count 1');
  });

  it('finds the page clean after the hook of Testing Library', () => {
    expect(document.body.innerHTML).toBe('');
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('fails in each third round', () => {
    render(createElement(Counter));
    expect(screen.getByRole('button').textContent).toBe(`count ${inject('round') % 3 ? 0 : 1}`);
  });
}
