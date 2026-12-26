import { renderToStaticMarkup } from 'react-dom/server';
import { Badge } from '../src/Badge';

test('renders the label', () => {
  const html = renderToStaticMarkup(<Badge item={{ label: 'new' }} loud={false} />);
  expect(html).toContain('title="quiet"');
  expect(html).toContain('</span>');
  expect(html).toContain(' new');
  expect(html).not.toContain('<b>');
  expect(html).toMatch(/class="[^"]*badge[^"]*"/);
  expect(html).toMatch(/src="[^"]*(logo\.svg|data:image)/);
});

test('renders the loud mark', () => {
  document.body.innerHTML = renderToStaticMarkup(<Badge item={{ label: 'new' }} loud />);
  expect(document.querySelector('b')?.textContent).toBe('!');
});
