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
  [
    'GET',
    /^\/p\/print\/api\/plugins\/print\/admin\/stations$/,
    () => ({ data: [] }),
  ],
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
