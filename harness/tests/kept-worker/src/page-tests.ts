import { describe, expect, inject, it, vi } from 'vitest';

import { bodyAtLoad, visit } from '../packages/page-at-load.cjs';
import { cleanups } from '../packages/registers-hook.mjs';
import { rate } from './rates.ts';

vi.mock('./rates.ts', () => ({ rate: vi.fn(() => document.body.childNodes.length) }));

export function testPage(): void {
  describe('a page', () => {
    it('is empty', () => {
      expect(document.body.innerHTML).toBe('');
      expect(document.title).toBe('');
      expect(document.cookie).toBe('');
    });

    it('has the first address', () => {
      expect(window.location.href).toBe('http://localhost:3000/');
      window.history.pushState({}, '', `/round/${inject('round')}?open=1`);
      expect(window.location.pathname).toBe(`/round/${inject('round')}`);
    });

    it('has empty storage', () => {
      expect(window.localStorage?.length ?? 0).toBe(0);
      expect(window.sessionStorage.length).toBe(0);
      window.localStorage?.setItem('round', String(inject('round')));
      window.sessionStorage.setItem('round', String(inject('round')));
      document.cookie = 'round=1';
      document.title = 'left behind';
    });

    it('has no listener of an earlier run', () => {
      let calls = 0;
      window.addEventListener('ping', () => {
        calls += 1;
        document.body.append('ping');
      });
      window.dispatchEvent(new Event('ping'));
      expect(calls).toBe(1);
      expect(document.body.textContent).toBe('ping');
    });

    it('has no property of an earlier run', () => {
      expect('leftBehind' in window).toBe(false);
      expect('leftBehind' in Element.prototype).toBe(false);
      Object.assign(window, { leftBehind: true, innerWidth: 10 });
      Object.assign(Element.prototype, { leftBehind: true });
    });

    it('has classes that do not extend the classes of an earlier run', ({ task }) => {
      const parents: string[] = [];
      let parent: unknown = Request;
      while (typeof parent === 'function' && parent !== Function.prototype) {
        parents.push(parent.name);
        parent = Object.getPrototypeOf(parent);
      }
      Object.assign(task.meta, { parents });
      expect(parents.length).toBeGreaterThan(0);
    });

    it('has no element definition of an earlier run', () => {
      expect(customElements.get('left-behind')).toBeUndefined();
      customElements.define('left-behind', class extends HTMLElement {});
    });
  });

  describe('a package', () => {
    it('that registers a hook when it loads cleans the page', () => {
      expect(document.body.innerHTML).toBe('');
      expect(cleanups.length).toBeGreaterThan(5);
    });

    it('that reads the page when it loads has the page of this run', () => {
      expect(bodyAtLoad).toBe(document.body);
      expect(visit()).toBe(1);
    });
  });

  describe('a mock', () => {
    it('reads the page', () => {
      document.body.innerHTML = '<p></p><p></p>';
      expect(rate()).toBe(2);
      expect(rate).toHaveBeenCalledTimes(1);
    });
  });

  it('fails in each third round', () => {
    expect(inject('round') % 3).not.toBe(0);
  });
}
