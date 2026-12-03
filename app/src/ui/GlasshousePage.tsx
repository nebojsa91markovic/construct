import { Button, Input } from '@gears-frontx/ui-kit';
import { ArrowLeft, ArrowRight, Lock, RotateCw, X } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import type { BlockedAction, Bounds, GlasshouseState } from '../glasshouse';
import { t } from '../translation';
import { BrowserBox, boxMessage } from './BrowserBox';
import styles from './glasshouse.module.css';

const blockedTexts = {
  download: 'Glasshouse.Blocked.Download',
  print: 'Glasshouse.Blocked.Print',
  tools: 'Glasshouse.Blocked.Tools',
} as const satisfies Record<BlockedAction, string>;

const hideGlasshouse = (): void => {
  void window.constructAgent.hideGlasshouse();
};

/**
 * The tabs, when there is more than one: each one's title, which shows it, and a button that
 * closes it. One tab needs no row.
 */
function GlasshouseTabs({ state }: { readonly state: GlasshouseState | null }): ReactNode {
  if (state === null || state.tabs.length < 2) {
    return null;
  }
  return (
    <ul id="glasshouse-tabs" className={styles.tabs} aria-label={t('Glasshouse.Tabs')}>
      {state.tabs.map((tab) => {
        const active = tab.id === state.activeTab;
        const title = tab.title === '' ? t('Glasshouse.NewTab') : tab.title;
        return (
          <li key={tab.id} className={active ? `${styles.tab} ${styles.tabActive}` : styles.tab}>
            <button
              type="button"
              className={styles.tabOpen}
              aria-current={active ? 'true' : undefined}
              title={title}
              onClick={() => {
                void window.constructAgent.selectGlasshouseTab(tab.id);
              }}
            >
              {title}
            </button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className={styles.tabClose}
              aria-label={t('Glasshouse.CloseTab', { title })}
              icon={<X />}
              onClick={() => {
                void window.constructAgent.closeGlasshouseTab(tab.id);
              }}
            />
          </li>
        );
      })}
    </ul>
  );
}

/**
 * A browser: tabs, an address bar with back, forward and reload, and the web page below it. Each
 * page is a view of the main process that this component only gives a box to, so it keeps running
 * while another tab or another page of the app is open.
 */
export function GlasshousePage(): ReactNode {
  const [state, setState] = useState<GlasshouseState | null>(null);
  const [draft, setDraft] = useState('');
  const [refused, setRefused] = useState(false);
  const address = state?.address ?? '';

  // The address bar follows the page, redirects included.
  useEffect(() => {
    setDraft(address);
  }, [address]);

  useEffect(() => window.constructAgent.onGlasshouseState(setState), []);
  const show = useCallback((bounds: Bounds) => {
    void window.constructAgent.showGlasshouse(bounds).then(setState);
  }, []);

  const waiting = state?.waiting ?? false;
  // The notice is on the screen by now: the page may open.
  useEffect(() => {
    if (waiting) {
      void window.constructAgent.stepGlasshouse('continue');
    }
  }, [waiting]);

  const submit = (event: FormEvent): void => {
    event.preventDefault();
    void window.constructAgent.goGlasshouse(draft).then((result) => {
      setRefused(result === 'refused');
    });
  };
  const step = (which: 'back' | 'forward' | 'reload') => () => {
    void window.constructAgent.stepGlasshouse(which);
  };

  const problem = state?.problem ?? null;
  const empty = state !== null && state.noStartAddress && address === '' && problem === null;
  return (
    <div className={styles.page}>
      <GlasshouseTabs state={state} />
      <form className={styles.bar} onSubmit={submit}>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Glasshouse.Back')}
          disabled={!state?.canGoBack}
          onClick={step('back')}
        >
          <ArrowLeft aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Glasshouse.Forward')}
          disabled={!state?.canGoForward}
          onClick={step('forward')}
        >
          <ArrowRight aria-hidden />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={t('Glasshouse.Reload')}
          onClick={step('reload')}
        >
          <RotateCw aria-hidden />
        </Button>
        <Input
          id="glasshouse-address"
          aria-label={t('Glasshouse.Address')}
          aria-invalid={refused || undefined}
          spellCheck={false}
          autoCapitalize="off"
          value={draft}
          onValueChange={(value) => {
            setDraft(value);
            setRefused(false);
          }}
        />
        <span
          id="glasshouse-restricted"
          className={styles.sign}
          title={t('Glasshouse.RestrictedHint')}
        >
          <Lock aria-hidden size={14} />
          {t('Glasshouse.Restricted')}
        </span>
      </form>
      {state?.screenshot === 'open' ? (
        <p id="glasshouse-screenshot" role="status" className={styles.info}>
          {t('Glasshouse.ScreenshotOpen')}
        </p>
      ) : null}
      {state?.blocked == null ? null : (
        <p id="glasshouse-blocked" role="status" className={styles.info}>
          {t(blockedTexts[state.blocked])}
        </p>
      )}
      {refused ? (
        <p id="glasshouse-refused" role="alert" className={styles.note}>
          {t('Glasshouse.Refused')}
        </p>
      ) : null}
      <BrowserBox
        id="glasshouse"
        problem={problem}
        show={show}
        hide={hideGlasshouse}
        reload={step('reload')}
      >
        {empty ? (
          <p id="glasshouse-empty" className={boxMessage}>
            {t('Glasshouse.NoStartAddress')}
          </p>
        ) : null}
      </BrowserBox>
    </div>
  );
}
