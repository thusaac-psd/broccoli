export type PrintStatus =
  | 'pending_approval'
  | 'pending'
  | 'claimed'
  | 'printing'
  | 'done'
  | 'failed'
  | 'canceled';

/** A move staff make on a job from the queue. */
export type StaffMove = 'approve' | 'cancel' | 'reprint' | 'pin';

export interface PrintJob {
  id: number;
  contest_id: number | null;
  user_id: number;
  username: string;
  display_name: string | null;
  /** Where the team sits, from the contest's seat plan. */
  room?: string | null;
  seat?: string | null;
  /** The title of the job's contest. */
  contest_title?: string | null;
  problem_label: string | null;
  submission_id: number | null;
  language: string;
  filename: string;
  pages_est: number | null;
  pages: number | null;
  target_printer: string | null;
  status: PrintStatus;
  /** The moves staff may make on the job now (staff queue only). */
  actions?: StaffMove[];
  claimed_by: string | null;
  claimed_printer: string | null;
  error: string | null;
  created_at: number | null;
  claimed_at: number | null;
  printed_at: number | null;
}

export type PrinterState = 'ready' | 'busy' | 'error' | 'unknown';

/** One printer of a station: its health and what it printed. */
export interface StationPrinter {
  name: string;
  state: PrinterState;
  reason: string | null;
  os_queue: number | null;
  pages_printed: number;
  jobs_done: number;
  jobs_in_printer: number;
  last_printed_at: number | null;
  stalled: boolean;
  /** Since when it has been stalled (seconds since the epoch), while it is. */
  stalled_since: number | null;
}

export interface PrintStation {
  name: string;
  online: boolean;
  version: string | null;
  last_seen: number | null;
  /** The rooms it prints; empty for every room no other station names. */
  rooms: string[];
  printers: StationPrinter[];
}

/** The stations with the contest's waiting jobs and unprinted rooms. */
export interface StationsResponse {
  data: PrintStation[];
  /** Jobs queued and not yet taken by a printer. */
  pending_jobs: number;
  /** The contest's rooms no station prints for. */
  unserved_rooms?: string[];
}

export interface SubmitResult {
  ok: boolean;
  jobs: number;
  pages: number;
  status: PrintStatus;
}

export interface ListResponse<T> {
  data: T[];
}

export interface PaginationMeta {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
}

export interface PagedResponse<T> {
  data: T[];
  pagination: PaginationMeta;
}

export interface ArbitraryJobInput {
  contest_id: number;
  problem_id?: number;
  filename: string;
  language?: string;
  source: string;
}

export interface AdminJobsQuery {
  page: number;
  per_page: number;
  search?: string;
  sort_by?: string;
  sort_order?: 'asc' | 'desc';
  status?: string;
  contest_id?: string;
  station?: string;
  printer?: string;
}

/** What a contest's print settings let a contestant do. */
export interface PrintSettings {
  enabled: boolean;
  allow_arbitrary: boolean;
}
