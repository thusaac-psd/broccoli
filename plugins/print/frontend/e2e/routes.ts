// The print plugin's API as the browser checks see it: `mockApi` answers
// with these whenever it serves the plugin.
import { type MockRoute, NOW } from '../../../../packages/web/e2e/api';

const PRINT_JOB = {
  id: 1,
  contest_id: 1,
  user_id: 2,
  username: 'alice',
  display_name: 'Alice',
  problem_label: 'A',
  submission_id: 3,
  language: 'cpp',
  filename: 'main.cpp',
  pages_est: 1,
  pages: null,
  location: 'Row 3',
  contest_title: 'Spring Cup',
  target_printer: null,
  status: 'pending',
  actions: ['cancel', 'pin'],
  claimed_by: null,
  claimed_printer: null,
  error: null,
  created_at: Math.floor(NOW / 1000) - 60,
  claimed_at: null,
  printed_at: null,
};

const PRINTER = {
  state: 'ready',
  reason: null,
  os_queue: 0,
  pages_printed: 0,
  jobs_done: 0,
  jobs_in_printer: 0,
  last_printed_at: null,
  stalled: false,
  stalled_since: null,
};

/** One desk with two printers, the second jammed and holding a job. */
export const STATIONS = {
  data: [
    {
      name: 'global/desk',
      online: true,
      version: '1.2.0',
      last_seen: Math.floor(NOW / 1000) - 5,
      rooms: [],
      printers: [
        {
          ...PRINTER,
          name: 'hp-1',
          pages_printed: 120,
          jobs_done: 40,
          last_printed_at: Math.floor(NOW / 1000) - 90,
        },
        {
          ...PRINTER,
          name: 'hp-2',
          state: 'error',
          reason: 'media-jam',
          pages_printed: 60,
          jobs_done: 22,
          jobs_in_printer: 1,
          stalled: true,
          stalled_since: Math.floor(NOW / 1000) - 240,
        },
      ],
    },
  ],
  pending_jobs: 3,
  unserved_rooms: [],
};

export const ROUTES: MockRoute[] = [
  [
    'GET',
    /^\/p\/print\/api\/plugins\/print\/admin\/jobs$/,
    () => ({
      data: [PRINT_JOB],
      pagination: { page: 1, per_page: 50, total: 1, total_pages: 1 },
    }),
  ],
  [
    'GET',
    /^\/p\/print\/api\/plugins\/print\/admin\/contests$/,
    () => ({ data: [{ id: 1, title: 'Spring Cup' }] }),
  ],
  ['GET', /^\/p\/print\/api\/plugins\/print\/admin\/stations$/, () => STATIONS],
  [
    'GET',
    /^\/p\/print\/api\/plugins\/print\/contests\/\d+\/settings$/,
    () => ({ enabled: true, allow_arbitrary: true }),
  ],
  [
    'GET',
    /^\/p\/print\/api\/plugins\/print\/jobs\/mine$/,
    () => ({ data: [] }),
  ],
];
