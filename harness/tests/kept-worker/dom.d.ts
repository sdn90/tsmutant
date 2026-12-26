interface HTMLElement {
  readonly id: string;
  readonly textContent: string;
  readonly childNodes: { readonly length: number };
  innerHTML: string;
  append(text: string): void;
}
declare var Element: { readonly prototype: object };
declare var HTMLElement: { new (): HTMLElement };
declare const document: { readonly body: HTMLElement; title: string; cookie: string };
declare const customElements: {
  get(name: string): object | undefined;
  define(name: string, element: new () => HTMLElement): void;
};
declare const window: {
  readonly location: { readonly href: string; readonly pathname: string };
  readonly history: { pushState(state: object, title: string, address: string): void };
  readonly localStorage: PageStorage | undefined;
  readonly sessionStorage: PageStorage;
  addEventListener(event: string, listener: () => void): void;
  dispatchEvent(event: Event): void;
};
interface PageStorage {
  readonly length: number;
  setItem(name: string, value: string): void;
}
