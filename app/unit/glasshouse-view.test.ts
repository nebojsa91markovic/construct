import { beforeEach, describe, expect, it, vi } from 'vitest';
import { made, standInEvent, standInWindow } from './electron-stand-in';

vi.mock('electron', async () => (await import('./electron-stand-in')).electron);

const { Glasshouse } = await import('../src/glasshouse-view');
const { GLASSHOUSE_STATE_CHANNEL } = await import('../src/glasshouse');

const bounds = { x: 0, y: 0, width: 100, height: 100 };

const make = (platform: NodeJS.Platform, captureAllowed = false) => {
  const stand = standInWindow(GLASSHOUSE_STATE_CHANNEL);
  const glasshouse = new Glasshouse(
    () => stand.window as never,
    { CONSTRUCT_GLASSHOUSE_URL: 'https://example.com/' },
    platform,
    captureAllowed,
  );
  return { ...stand, glasshouse };
};

beforeEach(() => {
  made.reset();
});

describe('the Glasshouse page, on a window stand-in', () => {
  it('protects the window from screenshots when the page is shown and frees it when it is hidden', () => {
    const { glasshouse, protection } = make('darwin');
    glasshouse.show(bounds);
    expect(protection).toEqual([true]);
    glasshouse.show(bounds);
    expect(protection).toEqual([true]);
    glasshouse.hide();
    expect(protection).toEqual([true, false]);
    glasshouse.show(bounds);
    expect(protection).toEqual([true, false, true]);
  });

  it('on macOS with captures allowed, leaves the window open to them and opens the start address at once', () => {
    const { glasshouse, protection } = make('darwin', true);
    const state = glasshouse.show(bounds);
    glasshouse.hide();
    expect(protection).toEqual([]);
    expect(state).toMatchObject({ screenshot: 'allowed', waiting: false });
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/']);
  });

  it('does not touch the window on Linux or Windows', () => {
    for (const platform of ['linux', 'win32'] as const) {
      const { glasshouse, protection } = make(platform);
      glasshouse.show(bounds);
      glasshouse.hide();
      expect(protection, platform).toEqual([]);
    }
  });

  it('on Linux, shows the notice first and opens the start address only when the page goes on', () => {
    const { glasshouse } = make('linux');
    const state = glasshouse.show(bounds);
    expect(state.screenshot).toBe('open');
    expect(state.waiting).toBe(true);
    expect(made.views[0]?.webContents.loaded).toEqual([]);
    glasshouse.step('continue');
    expect(made.views[0]?.webContents.loaded).toEqual(['https://example.com/']);
    expect(glasshouse.state().waiting).toBe(false);
  });

  it('on Linux, an address the person types opens at once and the start address is dropped', () => {
    const { glasshouse } = make('linux');
    glasshouse.show(bounds);
    glasshouse.go('https://typed.example/');
    glasshouse.step('continue');
    expect(made.views[0]?.webContents.loaded).toEqual(['https://typed.example/']);
  });

  it('on macOS and Windows, opens the start address at once, with nothing to wait for', () => {
    for (const platform of ['darwin', 'win32'] as const) {
      made.views.length = 0;
      const { glasshouse } = make(platform);
      expect(glasshouse.show(bounds).waiting, platform).toBe(false);
      expect(made.views[0]?.webContents.loaded, platform).toEqual(['https://example.com/']);
    }
  });

  it('shows a page that closed itself as stopped, and makes no new one until Reload', () => {
    const { glasshouse, children, sent } = make('darwin');
    glasshouse.show(bounds);
    const first = made.views[0];
    first?.webContents.navigate('https://example.com/closing');
    first?.webContents.fire('destroyed');
    expect(children).toEqual([]);
    expect(glasshouse.state()).toMatchObject({
      address: 'https://example.com/closing',
      problem: { kind: 'crashed' },
    });
    expect(sent.at(-1)).toMatchObject({ problem: { kind: 'crashed' } });
    // Showing the page again, or Back, makes no new page: one that closes itself as it loads
    // would otherwise be made and closed for as long as it is on the screen.
    glasshouse.show(bounds);
    glasshouse.step('back');
    expect(made.views).toHaveLength(1);

    glasshouse.step('reload');
    expect(made.views).toHaveLength(2);
    expect(made.views[1]?.webContents.loaded).toEqual(['https://example.com/closing']);
    expect(children).toEqual([made.views[1]]);
    expect(glasshouse.state().problem).toBeNull();
  });

  it('makes a new page for an address typed after the page closed itself', () => {
    const { glasshouse } = make('darwin');
    glasshouse.show(bounds);
    made.views[0]?.webContents.fire('destroyed');
    expect(glasshouse.go('https://typed.example/')).toBe('opened');
    expect(made.views).toHaveLength(2);
    expect(made.views[1]?.webContents.loaded).toEqual(['https://typed.example/']);
  });

  describe('tabs', () => {
    const product = 'https://product.example/';

    /** The Glasshouse page shown, with a second tab its page asked for. */
    const withSecondTab = () => {
      const stand = make('darwin');
      stand.glasshouse.show(bounds);
      const answer = made.views[0]?.webContents.windowOpen?.({ url: product });
      return { ...stand, answer };
    };

    it('opens a new window a page asks for in a new tab, shown in the box, and keeps the first page', () => {
      const { glasshouse, children, answer, sent } = withSecondTab();
      expect(answer).toEqual({ action: 'deny' });
      expect(made.views).toHaveLength(2);
      const [first, second] = made.views;
      expect(first?.webContents.loaded).toEqual(['https://example.com/']);
      expect(second?.webContents.loaded).toEqual([product]);
      expect(second?.bounds).toEqual(bounds);
      expect(children).toEqual([first, second]);
      expect(first?.visible.at(-1)).toBe(false);
      expect(second?.visible.at(-1)).toBe(true);
      const state = glasshouse.state();
      expect(state.tabs.map((tab) => tab.id)).toEqual([1, 2]);
      expect(state.activeTab).toBe(2);
      expect(sent.at(-1)).toMatchObject({ activeTab: 2 });
    });

    it('shows the first tab again as it was, and the bar follows the tab shown', () => {
      const { glasshouse } = withSecondTab();
      const [first, second] = made.views;
      first?.webContents.navigate('https://example.com/releases');
      second?.webContents.navigate(product);
      expect(glasshouse.state().address).toBe(product);

      glasshouse.selectTab(1);
      expect(first?.visible.at(-1)).toBe(true);
      expect(second?.visible.at(-1)).toBe(false);
      expect(glasshouse.state()).toMatchObject({
        activeTab: 1,
        address: 'https://example.com/releases',
      });
      // The page is the same one: nothing was loaded again.
      expect(first?.webContents.loaded).toEqual(['https://example.com/']);
      expect(made.views).toHaveLength(2);
    });

    it('names a tab by its page title, else by its address', () => {
      const { glasshouse } = withSecondTab();
      const [first, second] = made.views;
      first?.webContents.navigate('https://example.com/releases');
      if (first !== undefined) {
        first.webContents.title = 'Releases';
      }
      second?.webContents.navigate(product);
      expect(glasshouse.state().tabs).toEqual([
        { id: 1, title: 'Releases' },
        { id: 2, title: product },
      ]);
    });

    it('opens no tab for an address that is not a web one', () => {
      const { glasshouse } = make('darwin');
      glasshouse.show(bounds);
      for (const url of ['file:///etc/hosts', 'about:blank', 'mailto:someone@example.com']) {
        expect(made.views[0]?.webContents.windowOpen?.({ url })).toEqual({ action: 'deny' });
      }
      expect(made.views).toHaveLength(1);
      expect(glasshouse.state().tabs).toHaveLength(1);
    });

    it('closes a tab with its page and shows the tab before it; the last tab stays', () => {
      const { glasshouse, children } = withSecondTab();
      const [first, second] = made.views;
      glasshouse.closeTab(2);
      expect(second?.webContents.closed).toBe(true);
      expect(children).toEqual([first]);
      expect(first?.visible.at(-1)).toBe(true);
      expect(glasshouse.state()).toMatchObject({ tabs: [{ id: 1 }], activeTab: 1 });

      glasshouse.closeTab(1);
      expect(first?.webContents.closed).toBe(false);
      expect(glasshouse.state().tabs).toHaveLength(1);
    });

    it('takes out the tab of a page that closed itself while another tab is open', () => {
      const { glasshouse } = withSecondTab();
      made.views[1]?.webContents.fire('destroyed');
      expect(glasshouse.state()).toMatchObject({ tabs: [{ id: 1 }], activeTab: 1, problem: null });
      expect(made.views[0]?.visible.at(-1)).toBe(true);
    });

    it('applies restricted mode to a new tab: its shortcut to developer tools is refused', () => {
      const { glasshouse } = withSecondTab();
      const [event] = made.views[1]?.webContents.fire('before-input-event', standInEvent(), {
        type: 'keyDown',
        key: '',
        code: 'F12',
        control: false,
        meta: false,
        shift: false,
        alt: false,
      }) ?? [undefined];
      expect(event).toMatchObject({ defaultPrevented: true });
      expect(glasshouse.state().blocked).toBe('tools');
    });

    it('sets the shared session up once: one download refusal for all the tabs', () => {
      withSecondTab();
      const ses = made.sessions.get('persist:glasshouse');
      expect(ses?.listeners.get('will-download')).toHaveLength(1);
    });

    it('opens a tab asked for while another page of the app is open, and shows it on return', () => {
      const { glasshouse, children } = make('darwin');
      glasshouse.show(bounds);
      glasshouse.hide();
      made.views[0]?.webContents.windowOpen?.({ url: product });
      expect(made.views[1]?.webContents.loaded).toEqual([product]);
      expect(made.views[1]?.visible).not.toContain(true);
      expect(children).not.toContain(made.views[1]);
      glasshouse.show(bounds);
      expect(made.views[1]?.visible.at(-1)).toBe(true);
      expect(made.views[0]?.visible.at(-1)).toBe(false);
    });
  });

  it('refuses every permission, the clipboard included', () => {
    const { glasshouse } = make('darwin');
    glasshouse.show(bounds);
    const ses = made.sessions.get('persist:glasshouse');
    for (const permission of ['clipboard-sanitized-write', 'fullscreen', 'notifications']) {
      expect(ses?.ask(permission), permission).toBe(false);
    }
  });
});
