import type { ElectronApplication, Page } from '@playwright/test';
import { expect, gate, recordOpenedLinks, test, withStandIn } from './fixtures';
import type { Session } from './fixtures';
import { gridPlaces, now, settingsReply, widget } from './dashboard-shared';
import type { StandInWidget } from './dashboard-shared';
import { screenshotBothThemes } from './screenshots';
import { readFileSync } from 'node:fs';
import path from 'node:path';

interface Task {
  readonly name: string;
  readonly product?: string;
  readonly project: string;
  readonly activity: string;
  readonly ticket: string;
  /** Where the ticket opens in its tracker; none for a task whose tracker has no address. */
  readonly ticketUrl?: string;
  readonly epic?: string;
  readonly story?: string;
  readonly minutes: number;
  readonly sessions?: number;
  readonly unclear?: boolean;
}

/** A sample week: 22 hours in nine tasks. */
const weekTasks: readonly Task[] = [
  {
    name: 'Fix iOS login bug',
    product: 'Atlas',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    ticketUrl: 'https://tracker.example/issue/MOB-214',
    minutes: 370,
  },
  {
    name: 'Draft Q1 roadmap',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-31',
    minutes: 270,
  },
  {
    name: 'Write onboarding spec',
    project: 'Mobile app',
    activity: 'Documentation',
    ticket: 'MOB-220',
    minutes: 200,
  },
  {
    name: 'Demo for Tuesday review',
    project: 'Website',
    activity: 'Meetings',
    ticket: 'WEB-118',
    minutes: 165,
  },
  {
    name: 'Interview two designers',
    project: 'Team',
    activity: 'Hiring',
    ticket: '',
    minutes: 120,
  },
  {
    name: 'Send Q1 budget to finance',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-29',
    minutes: 75,
  },
  {
    name: 'Pricing page copy review',
    project: 'Website',
    activity: 'Documentation',
    ticket: '',
    minutes: 50,
  },
  { name: '1:1 with Mark', project: 'Team', activity: 'Meetings', ticket: '', minutes: 45 },
  {
    name: 'Reply to Anna on launch date',
    project: 'Website',
    activity: 'Communication',
    ticket: 'WEB-121',
    minutes: 25,
  },
];

/** The same work on the one day. */
const dayTasks: readonly Task[] = [
  {
    name: 'Fix iOS login bug',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    minutes: 125,
  },
  {
    name: 'Send Q1 budget to finance',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-29',
    minutes: 75,
  },
  {
    name: 'Outline Q1 roadmap',
    project: 'Q1 planning',
    activity: 'Planning',
    ticket: 'PLAN-31',
    minutes: 55,
  },
  { name: 'Prep designer interview', project: 'Team', activity: 'Hiring', ticket: '', minutes: 30 },
  {
    name: 'Reply to Anna on launch date',
    project: 'Website',
    activity: 'Communication',
    ticket: 'WEB-121',
    minutes: 25,
  },
];

interface Request {
  readonly days: readonly { readonly label: string }[];
  readonly widget?: string;
}

interface Agent {
  /** The tasks of the week instead of the sample ones, as the setup matched them to the list. */
  matched?: readonly Task[];
  collecting: boolean;
  empty: boolean;
  document: ReturnType<typeof gridPlaces>;
  hold: Promise<void> | null;
  readonly requests: Request[];
  /** What the window asked for the sessions of a task. */
  readonly sessionRequests: { group?: string; widget?: string; group_by?: string }[];
}

/** The Time tracker's document: what the agent writes by default. */
const trackerWidgets: readonly StandInWidget[] = [
  widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'project' }),
  widget('tasks', 'task_list', [0, 6, 12, 11]),
];

function newAgent(overrides: Partial<Agent> = {}): Agent {
  return {
    collecting: true,
    empty: false,
    document: gridPlaces(trackerWidgets),
    hold: null,
    requests: [],
    sessionRequests: [],
    ...overrides,
  };
}

/** The agent's key of a task: name, product, activity, ticket and project, joined. */
function taskKey(task: Task): string {
  return [
    task.name,
    task.product ?? 'No product',
    task.activity,
    task.ticket || 'No ticket',
    task.project,
    task.unclear ? '1' : '',
  ].join('\u001f');
}

/** The common list the app ships, as the agent sends it with the tasks. */
const commonList = (
  JSON.parse(
    readFileSync(path.resolve(__dirname, '../../agent/src/activity/common.json'), 'utf8'),
  ) as {
    groups: {
      name: string;
      frequency: string;
      activities: { name: string }[];
    }[];
  }
).groups.flatMap((group) =>
  group.activities.map(({ name }) => ({
    name,
    group: group.name,
    frequency: group.frequency,
  })),
);

function numbersReply(agent: Agent, request: Request): string {
  const tasks =
    agent.matched ?? (agent.empty ? [] : request.days.length === 1 ? dayTasks : weekTasks);
  const total = tasks.reduce((sum, task) => sum + task.minutes, 0);
  return JSON.stringify({
    total_minutes: total,
    session_count: tasks.length,
    hidden_project_count: 0,
    groups: tasks.map((task) => ({
      key: taskKey(task),
      minutes: task.minutes,
      share: task.minutes / total,
      session_count: task.sessions ?? 1,
      task: {
        name: task.name,
        product: task.product ?? '',
        project: task.project,
        activity: task.activity,
        ticket: task.ticket,
        ticket_url: task.ticketUrl ?? '',
        epic: task.epic ?? '',
        story: task.story ?? '',
        unclear: task.unclear === true,
      },
    })),
    activities: tasks.length === 0 ? [] : commonList,
    days: request.days.map((day, index) => ({
      label: day.label,
      minutes: index === 0 ? total : 0,
    })),
  });
}

async function withAgent(
  session: Session,
  agent: Agent,
  check: (page: Page, app: ElectronApplication) => Promise<void>,
): Promise<void> {
  await withStandIn(
    session,
    async (line) => {
      if (line.startsWith('dashboard-numbers ')) {
        const request = JSON.parse(line.slice('dashboard-numbers '.length)) as Request;
        agent.requests.push(request);
        await (agent.hold ?? Promise.resolve());
        return numbersReply(agent, request);
      }
      if (line.startsWith('dashboard-sessions ')) {
        agent.sessionRequests.push(
          JSON.parse(line.slice('dashboard-sessions '.length)) as {
            group?: string;
            widget?: string;
            group_by?: string;
          },
        );
        return JSON.stringify({ total: 3, next_offset: null, sessions: [] });
      }
      if (line === 'dashboard-get') {
        return JSON.stringify({ document: agent.document });
      }
      if (line === 'settings-get') {
        return settingsReply(agent.collecting);
      }
      return JSON.stringify({
        status: 'running',
        version: '0.1.0',
        pid: 42,
        model: 'example-model',
      });
    },
    async (page, app) => {
      await page.clock.install({ time: now });
      await page.reload();
      await page.getByRole('button', { name: 'Dashboard', exact: true }).click();
      await check(page, app);
    },
  );
}

test('the Time tracker shows the week: time spent by projects and the tasks', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(page.getByRole('heading', { name: 'Time tracker', level: 1 })).toBeVisible();
    await expect(page.locator('#dashboard-period')).toHaveText('This week · Nov 16 – Nov 22');
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    const rows = page.locator('#spent-time-spent li');
    await expect(rows).toHaveCount(4);
    await expect(rows.first()).toContainText('Mobile app');
    await expect(rows.first()).toContainText('2 tasks');
    await expect(rows.first()).toContainText('9 h 30 min · 43%');
    await expect(rows.nth(2)).toContainText('4 h · 18%');
    // The clock stands at 10:00 and may move on a minute while the page is counted again.
    await expect(page.locator('#tracker-updated')).toHaveText(/^Updated 10:0\d$/);

    // The same time, added up by activity types and by tickets: each way adds up to the total.
    for (const [by, count] of [
      ['activity', 6],
      ['ticket', 7],
    ] as const) {
      await page.locator(`#spent-by-${by}`).click();
      await expect(rows).toHaveCount(count);
    }
    await expect(rows.last()).toContainText('No ticket');
    await expect(rows.first()).toContainText('MOB-214');
    await page.locator('#spent-by-project').click();

    // The tasks, longest first, with their project, activity and ticket.
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks).toHaveCount(9);
    // The whole line of a task: with a product it leads the meta line, with none nothing does.
    await expect(tasks.first()).toHaveText(
      /^Fix iOS login bug\s*Atlas · Mobile app · Development · MOB-214\s*6 h 10 min$/,
    );
    await expect(tasks.nth(1)).toHaveText(
      /^Draft Q1 roadmap\s*Q1 planning · Planning · PLAN-31\s*4 h 30 min$/,
    );
    await expect(tasks.nth(4)).toHaveText(
      /^Interview two designers\s*Team · Hiring · No ticket\s*2 h$/,
    );

    await screenshotBothThemes(page, 'time-tracker-week');
    // The window asks for each block by its id, with the seven days of the week.
    expect(agent.requests.some((r) => r.widget === 'time-spent' && r.days.length === 7)).toBe(true);
  });
});

test('the Day switch counts one day and the arrows step by a day', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    await page.locator('#tracker-view-day').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Today · Wed, Nov 18');
    await expect(page.locator('#value-time-spent')).toHaveText('5 h 10 min');
    await expect(page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' })).toHaveCount(5);
    // There is no tracked time in the future.
    await expect(page.locator('#tracker-next')).toBeDisabled();
    await page.locator('#tracker-previous').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Yesterday · Tue, Nov 17');
    await expect(page.locator('#tracker-next')).toBeEnabled();
    await page.locator('#tracker-next').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Today · Wed, Nov 18');
    await screenshotBothThemes(page, 'time-tracker-day');
    await page.locator('#tracker-view-week').click();
    await page.locator('#tracker-previous').click();
    await expect(page.locator('#dashboard-period')).toHaveText('Last week · Nov 9 – Nov 15');
  });
});

test('the task list is filtered by project and by activity', async ({ session }) => {
  await withAgent(session, newAgent(), async (page) => {
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks).toHaveCount(9);
    await page.getByLabel('Project', { exact: true }).selectOption('Website');
    await expect(tasks).toHaveCount(3);
    await page.getByLabel('Activity', { exact: true }).selectOption('Documentation');
    await expect(tasks).toHaveCount(1);
    await expect(tasks.first()).toContainText('Pricing page copy review');
    await page.getByLabel('Project', { exact: true }).selectOption('Team');
    await expect(page.getByText('No tasks match the filters.')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-no-match');
  });
});

/** Takes the file a page offers for download in the page, so no dialog of the system opens. */
async function stubDownload(page: Page): Promise<void> {
  await page.evaluate(() => {
    const made = URL.createObjectURL.bind(URL);
    Reflect.set(window, 'exported', []);
    URL.createObjectURL = (blob: Blob | MediaSource): string => {
      (Reflect.get(window, 'exported') as unknown[]).push(blob);
      return made(blob);
    };
    HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement): void {
      Reflect.set(window, 'exportedName', this.download);
    };
  });
}

test('Export CSV gives a row for each task and the totals by project and by activity type', async ({
  session,
}) => {
  await withAgent(session, newAgent(), async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
    await stubDownload(page);
    await page.locator('#tracker-export').click();
    const { bytes, text } = await page.evaluate(async () => {
      const blobs = Reflect.get(window, 'exported') as Blob[];
      const blob = blobs[0];
      return {
        bytes: blob === undefined ? [] : [...new Uint8Array(await blob.slice(0, 3).arrayBuffer())],
        text: (await blob?.text()) ?? '',
      };
    });
    // The byte-order mark makes Excel read the file as UTF-8 (`text()` itself drops it).
    expect(bytes).toEqual([0xef, 0xbb, 0xbf]);
    const lines = text.split('\r\n');
    expect(lines[0]).toBe('Period,Project,Activity type,Task,Ticket,Hours');
    expect(lines[1]).toBe(
      '2026-11-16 to 2026-11-22,Mobile app,Development,Fix iOS login bug,MOB-214,6.17',
    );
    expect(lines).toContain('Total,,,,,22.00');
    expect(lines).toContain('By project,,,,,Hours,Share');
    expect(lines).toContain('Mobile app,,,,,9.50,43%');
    expect(lines).toContain('By activity type,,,,,Hours,Share');
    expect(lines.slice(1, 10)).toHaveLength(9);
    expect(await page.evaluate(() => Reflect.get(window, 'exportedName'))).toBe(
      'time-tracker-week-2026-11-16.csv',
    );
  });
});

test('the name of a task in the task list opens the sessions of its task', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await page.getByRole('button', { name: 'Open the sessions of Fix iOS login bug' }).click();
    await expect(page.getByRole('dialog')).toContainText('Fix iOS login bug');
    await expect(page.getByRole('dialog')).not.toContainText('\u001f');
    await expect(page.locator('#drill-count')).toHaveText('0 of 3 sessions');
    // The window asked for the sessions of that task, by the agent's own key, of the list's block.
    const [asked] = agent.sessionRequests;
    expect(asked).toMatchObject({
      group: taskKey(weekTasks[0] as Task),
      widget: 'tasks',
    });
  });
});

test('a ticket with an address opens in the browser and one without is plain text', async ({
  session,
}) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page, app) => {
    const opened = await recordOpenedLinks(app);
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    // PLAN-31 has no address: its key is text, not a button.
    await expect(tasks.nth(1)).toContainText('PLAN-31');
    await expect(tasks.nth(1).getByRole('button', { name: /PLAN-31/ })).toHaveCount(0);
    await tasks.first().scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-ticket-link');
    await page.getByRole('button', { name: 'Open MOB-214 in its tracker' }).click();
    await expect.poll(opened).toEqual(['https://tracker.example/issue/MOB-214']);
    // The sessions were not opened.
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(agent.sessionRequests).toEqual([]);
  });
});

test('a ticket in the Time spent rows opens the sessions of that ticket', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    await page.locator('#spent-by-ticket').click();
    await page
      .locator('#spent-time-spent')
      .getByRole('button', { name: 'Open the sessions of MOB-214' })
      .click();
    await expect(page.getByRole('dialog')).toContainText('MOB-214');
    await expect(page.locator('#drill-count')).toHaveText('0 of 3 sessions');
    // The window asked for the sessions of that ticket, grouped by ticket.
    expect(agent.sessionRequests[0]).toMatchObject({ group: 'MOB-214', group_by: 'ticket' });
  });
});

test('the report for the lead has every part and no message text', async ({ session }) => {
  const matched: readonly Task[] = [
    ...weekTasks,
    {
      name: 'Hotfix for the payment partner',
      project: 'Mobile app',
      activity: 'Urgent request',
      ticket: 'MOB-230',
      minutes: 90,
    },
    {
      name: 'Call the printer back',
      project: 'Team',
      activity: 'Urgent request',
      ticket: '',
      minutes: 30,
      sessions: 2,
    },
    // Work of an activity of the common list: it has occurrences and a target.
    {
      name: 'Size the market | *draft*',
      project: 'Strategy',
      activity: 'Market analysis',
      ticket: 'STR-4',
      minutes: 45,
      sessions: 3,
    },
  ];
  await withAgent(session, newAgent({ matched }), async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('24 h 45 min');
    await stubDownload(page);
    await page.locator('#tracker-report').click();
    const body = page.locator('#report-body');
    for (const id of ['tasks', 'activities', 'urgent', 'meetings', 'unassigned']) {
      await expect(body.locator(`#report-${id}`)).toBeVisible();
    }
    await expect(body.locator('#report-urgent')).toContainText('Urgent request 1');
    await expect(body.locator('#report-urgent')).toContainText('2 h');
    await expect(body.locator('#report-urgent')).not.toContainText('payment partner');
    await expect(body.locator('#report-meetings')).toContainText('3 h 30 min');
    // No-ticket work, an urgent request included, with its title hidden here as well.
    await expect(body.locator('#report-unassigned')).toContainText('Urgent request 2');
    await expect(body.locator('#report-unassigned')).not.toContainText('printer');
    await expect(body.locator('#report-activities')).toContainText('Target: Once');
    await expect(body.locator('#report-activities')).toContainText('3 occurrences · 45 min');
    await screenshotBothThemes(page, 'time-tracker-report');
    await body.locator('#report-urgent').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-report-urgent');
    await page.locator('#report-download').click();
    const text = await page.evaluate(
      async () => (await (Reflect.get(window, 'exported') as Blob[])[0]?.text()) ?? '',
    );
    // The file has the sections of the preview.
    for (const heading of [
      '# Time report, 2026-11-16 to 2026-11-22',
      'Total: 24 h 45 min',
      '## Time by activity',
      '## Time by project',
      '## Tasks: 22 h 45 min',
      '## Activities',
      '### Identify the opportunity (target: Once)',
      '## Urgent requests: 2 h',
      '## Meetings: 3 h 30 min',
      '## Unassigned time (no ticket): 4 h 5 min',
    ]) {
      expect(text).toContain(heading);
    }
    expect(text).toContain('| Urgent request 1 | Mobile app | Urgent request | 1 h 30 min |');
    expect(text).toContain('| Market analysis | 3 | 45 min |');
    expect(text).toContain(
      '| Size the market \\| \\*draft\\* | Strategy | Market analysis | 45 min |',
    );
    expect(text).not.toContain('payment partner');
    expect(text).not.toContain('printer');
    expect(await page.evaluate(() => Reflect.get(window, 'exportedName'))).toBe(
      'time-tracker-report-2026-11-16-to-2026-11-22.md',
    );
    // With the titles asked for, they come.
    await page.getByRole('switch', { name: 'Name urgent requests by their titles' }).click();
    await expect(body.locator('#report-urgent')).toContainText('Hotfix for the payment partner');
    await body.locator('#report-urgent').scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-report-titles');
  });
});

test('the report of the Day view names that day', async ({ session }) => {
  await withAgent(session, newAgent(), async (page) => {
    await page.locator('#tracker-view-day').click();
    await expect(page.locator('#value-time-spent')).toHaveText('5 h 10 min');
    await stubDownload(page);
    await page.locator('#tracker-report').click();
    await expect(page.getByRole('dialog')).toContainText('Report for the lead, 2026-11-18');
    await page.locator('#report-download').click();
    const text = await page.evaluate(
      async () => (await (Reflect.get(window, 'exported') as Blob[])[0]?.text()) ?? '',
    );
    expect(text).toContain('# Time report, 2026-11-18\n');
    expect(text).toContain('Total: 5 h 10 min');
    expect(await page.evaluate(() => Reflect.get(window, 'exportedName'))).toBe(
      'time-tracker-report-2026-11-18.md',
    );
  });
});

test('the page waits while the agent reads the history', async ({ session }) => {
  const release = gate();
  const agent = newAgent({ hold: release.promise });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#dashboard-reading')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-reading');
    release.release();
    await expect(page.locator('#value-time-spent')).toHaveText('22 h');
  });
});

test('a week with no time says there is nothing to show', async ({ session }) => {
  await withAgent(session, newAgent({ empty: true }), async (page) => {
    await expect(page.locator('#dashboard-empty')).toBeVisible();
    await expect(page.getByText('Nothing to show')).toBeVisible();
    await expect(page.locator('#tracker-export')).toBeDisabled();
    await screenshotBothThemes(page, 'time-tracker-nothing');
  });
});

test('with collection off the page says so and points to Settings', async ({ session }) => {
  await withAgent(session, newAgent({ collecting: false, empty: true }), async (page) => {
    await expect(page.locator('#dashboard-off')).toBeVisible();
    await expect(page.getByText('Collection is off')).toBeVisible();
    await screenshotBothThemes(page, 'time-tracker-off');
    await page.locator('#dashboard-open-settings').click();
    await expect(page.getByRole('heading', { name: 'Settings', level: 1 })).toBeVisible();
  });
});

test('a block the chat adds or regroups shows without a reload', async ({ session }) => {
  const agent = newAgent({ document: gridPlaces([trackerWidgets[1] as StandInWidget]) });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#tasks-tasks')).toBeVisible();
    await expect(page.locator('#spent-time-spent')).toHaveCount(0);
    // The chat adds the time spent above the tasks.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 0, 12, 6], { group_by: 'activity' }),
      widget('tasks', 'task_list', [0, 6, 12, 11]),
    ]);
    await expect(page.locator('#spent-time-spent')).toBeVisible();
    // It opens on the grouping the document names.
    await expect(page.locator('#spent-by-activity')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('#spent-time-spent li').first()).toContainText('Development');
    // It moves the tasks above the time spent.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 11, 12, 6], { group_by: 'activity' }),
      widget('tasks', 'task_list', [0, 0, 12, 11]),
    ]);
    // It regroups the time spent by tickets.
    agent.document = gridPlaces([
      widget('time-spent', 'time_spent', [0, 11, 12, 6], { group_by: 'ticket' }),
      widget('tasks', 'task_list', [0, 0, 12, 11]),
    ]);
    await expect(page.locator('#spent-by-ticket')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('#spent-time-spent li').first()).toContainText('MOB-214');
    await expect
      .poll(async () => {
        const spent = await page.locator('#widget-time-spent').boundingBox();
        const list = await page.locator('#widget-tasks').boundingBox();
        return spent !== null && list !== null && spent.y > list.y;
      })
      .toBe(true);
  });
});

test('a document the person changed keeps drawing its old widgets', async ({ session }) => {
  const old = gridPlaces([
    widget('total', 'total', [0, 0, 12, 2]),
    widget('by-project', 'table', [0, 2, 12, 5], { group_by: 'project' }),
  ]);
  await withAgent(session, newAgent({ document: old }), async (page) => {
    // The page of a document with none of the Time tracker's blocks is the Dashboard it was.
    await expect(page.getByRole('heading', { name: 'Dashboard', level: 1 })).toBeVisible();
    await expect(page.locator('#tracker-export')).toHaveCount(0);
    await expect(page.locator('#widget-by-project h2')).toHaveText('Time by project');
    await expect(page.locator('#value-total')).toBeVisible();
  });
});

/** A week where the setup matched the work to the common list: a long session became two tasks. */
const matchedTasks: readonly Task[] = [
  {
    name: 'Competitors of the Learn app in Turkey',
    project: 'Learn',
    activity: 'Competitive landscape review',
    ticket: '',
    minutes: 150,
    sessions: 2,
  },
  {
    name: 'Parents who buy the Learn app',
    project: 'Learn',
    activity: 'Persona definition',
    ticket: '',
    minutes: 90,
  },
  {
    name: 'Size the reading market in Poland',
    project: 'Learn',
    activity: 'Market analysis',
    ticket: '',
    minutes: 120,
    unclear: true,
  },
  {
    name: 'Fix iOS login bug',
    project: 'Mobile app',
    activity: 'Development',
    ticket: 'MOB-214',
    minutes: 370,
  },
];

test('the Time tracker shows the common activities with time, occurrences and target', async ({
  session,
}) => {
  const agent = newAgent({ matched: matchedTasks });
  await withAgent(session, agent, async (page) => {
    const list = page.locator('section[aria-label="Activities"]');
    await expect(list).toBeVisible();
    // Only the activities with time are there, each in its group; the others are left out.
    await expect(list.locator('li')).toHaveCount(3);
    await expect(list.getByText('Identify the opportunity')).toBeVisible();
    await expect(list.getByText('Define target customers')).toBeVisible();
    await expect(list.getByText('Target:')).toHaveCount(2);
    const review = list.locator('li', { hasText: 'Competitive landscape review' });
    await expect(review).toContainText('2 occurrences');
    await expect(review).toContainText('Competitors of the Learn app in Turkey');
    await expect(review).toContainText('2 h 30 min');
    await expect(review).not.toContainText('Needs review');
    await expect(list.locator('li', { hasText: 'Persona definition' })).toContainText(
      '1 occurrence',
    );
    // An unclear occurrence is marked for review.
    await expect(list.locator('li', { hasText: 'Market analysis' })).toContainText('Needs review');
    // The target of each group.
    await expect(list.getByText('Target: Once').first()).toBeVisible();
    // An activity with no work is left out, and so is a group with none.
    await expect(list.locator('li', { hasText: 'Trend identification' })).toHaveCount(0);
    await expect(list.getByText('Not recorded')).toHaveCount(0);
    // The work that is none of them keeps its type in the list of tasks.
    await expect(page.locator('#tasks-tasks')).toContainText('Mobile app · Development');
    await list.scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-activities');
  });
});

test('with only unmatched work the activities say there is none with time', async ({ session }) => {
  const agent = newAgent();
  await withAgent(session, agent, async (page) => {
    const list = page.locator('section[aria-label="Activities"]');
    await expect(list.locator('li')).toHaveCount(0);
    await expect(list.getByText('No activities with time in this period.')).toBeVisible();
    await list.scrollIntoViewIfNeeded();
    await screenshotBothThemes(page, 'time-tracker-activities-none');
  });
});

// The agent moves an urgent request into an activity of its own (its tests cover that); this
// covers the drawing only: a task of an activity outside the common list shows in the rows by
// activity type and in the task list.
test('a task of an activity outside the common list shows by activity type and in the tasks', async ({
  session,
}) => {
  const urgent: Task = {
    name: 'Fix the checkout for the launch partner',
    project: 'Website',
    activity: 'Urgent request',
    ticket: 'WEB-130',
    minutes: 95,
  };
  const agent = newAgent({ matched: [urgent, ...weekTasks.slice(0, 4)] });
  await withAgent(session, agent, async (page) => {
    await page.locator('#spent-by-activity').click();
    const rows = page.locator('#spent-time-spent li');
    await expect(rows.filter({ hasText: 'Urgent request' })).toContainText('1 h 35 min · 9%');
    const tasks = page.locator('#tasks-tasks li').filter({ hasNotText: 'Task' });
    await expect(tasks.filter({ hasText: 'Website · Urgent request · WEB-130' })).toHaveCount(1);
    await screenshotBothThemes(page, 'time-tracker-urgent-request');
  });
});

// The agent counts the groupings (its tests cover the numbers); this covers the drawing: each
// way of adding up the week shows its rows, with the time of no epic, story, incoming task or
// meeting as one "Unassigned" row, and every way adds up to the one total.
test('the time is added up by task, incoming task, meeting, epic and story with the unassigned time', async ({
  session,
}) => {
  const grouped: readonly Task[] = [
    {
      name: 'Fix iOS login bug',
      project: 'Mobile app',
      activity: 'Development',
      ticket: 'MOB-214',
      epic: 'Mobile sign-in',
      story: 'Login on iOS',
      minutes: 370,
    },
    {
      name: 'Write onboarding spec',
      project: 'Mobile app',
      activity: 'Documentation',
      ticket: 'MOB-220',
      epic: 'Mobile sign-in',
      minutes: 200,
    },
    {
      name: 'Fix the checkout for the launch partner',
      project: 'Website',
      activity: 'Urgent request',
      ticket: 'WEB-130',
      minutes: 95,
    },
    {
      name: 'Demo for Tuesday review',
      project: 'Website',
      activity: 'Meetings',
      ticket: 'WEB-118',
      minutes: 165,
    },
    { name: '1:1 with Mark', project: 'Team', activity: 'Meetings', ticket: '', minutes: 45 },
    {
      name: 'Pricing page copy review',
      project: 'Website',
      activity: 'Documentation',
      ticket: '',
      minutes: 50,
    },
  ];
  const agent = newAgent({ matched: grouped });
  await withAgent(session, agent, async (page) => {
    await expect(page.locator('#value-time-spent')).toHaveText('15 h 25 min');
    const rows = page.locator('#spent-time-spent li');
    const expected = {
      task: [6, 'Fix iOS login bug'],
      incoming: [2, 'Fix the checkout for the launch partner'],
      meeting: [3, 'Demo for Tuesday review'],
      epic: [2, 'Mobile sign-in'],
      story: [2, 'Login on iOS'],
    } as const;
    for (const [by, [count, first]] of Object.entries(expected)) {
      await page.locator(`#spent-by-${by}`).click();
      await expect(rows).toHaveCount(count);
      await expect(rows.first()).toContainText(first);
      if (by !== 'task') {
        await expect(rows.last()).toContainText('Unassigned');
      }
      await screenshotBothThemes(page, `time-tracker-by-${by}`);
    }
    // The unassigned time of a grouping is what the rows before it leave of the total.
    await page.locator('#spent-by-epic').click();
    await expect(rows.first()).toContainText('9 h 30 min · 62%');
    await expect(rows.last()).toContainText('5 h 55 min · 38%');
  });
});
