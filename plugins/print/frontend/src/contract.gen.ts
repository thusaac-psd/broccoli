// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

/** What the plugin holds its callers to. */
export const LIMITS = {
  AHEAD_MAX: 100,
} as const;

export type ArbitraryJobRequest = {
  /**
   * Problem the code was written against, when printed from a contest
   * problem page. Combined with the route's contest to label the printout.
   */
  problem_id?: number;
  filename: string;
  language?: string;
  source: string;
};

/**
 * What a contest's print settings let a contestant do.
 */
export type ContestSettings = {
  enabled: boolean;
  /**
   * Whether pasted code may be printed too.
   */
  allow_arbitrary: boolean;
};

/**
 * One thing or a list of them, whole.
 */
export type Data<T> = {
  data: T;
};

/**
 * One page of the staff queue, in the shape the host's lists read.
 */
export type JobPage = {
  data: Array<JobRow>;
  pagination: Pagination;
};

/**
 * A print job without its source body.
 */
export type JobRow = {
  id: number;
  contest_id: number | null;
  user_id: number;
  username: string;
  /**
   * The contestant's name now, as their account has it.
   */
  display_name: string | null;
  problem_label: string | null;
  submission_id: number | null;
  language: string;
  filename: string;
  pages_est: number | null;
  pages: number | null;
  /**
   * The printer staff pinned the job to, with its station.
   */
  target_station: string | null;
  target_printer: string | null;
  status: JobStatus;
  claimed_by: string | null;
  claimed_printer: string | null;
  error: string | null;
  /**
   * Whether a copy is, or may be, on paper, so another one is a second.
   */
  may_be_printed: boolean;
  /**
   * How many jobs wait before this one for the same printers, counted up
   * to [`AHEAD_MAX`]; only on the caller's own oldest queued job.
   */
  ahead: number | null;
  /**
   * Where the contestant sits in the job's contest, if staff set it.
   */
  room: string | null;
  seat: string | null;
  /**
   * The title of the job's contest.
   */
  contest_title: string | null;
  created_at: number | null;
  claimed_at: number | null;
  printed_at: number | null;
  /**
   * The moves staff may make on the job now, filled for the staff queue.
   */
  actions: Array<StaffMove>;
};

export type JobStatus = "pending_approval" | "pending" | "claimed" | "printing" | "done" | "failed" | "canceled";

export type JobWithSource = {
  id: number;
  source: string;
  language: string;
  filename: string;
  username: string;
  display_name: string | null;
};

/**
 * The job moved as asked.
 */
export type Moved = {
  ok: boolean;
};

export type Pagination = {
  page: number;
  per_page: number;
  total: number;
  total_pages: number;
};

/**
 * The printer staff send a job to; none lets any printer take it.
 */
export type PinRequest = {
  target: PrinterRef | null;
};

/**
 * One printer of one station: two stations may both have a "main".
 */
export type PrinterRef = {
  station: string;
  printer: string;
};

/**
 * What a station's printer is doing, as the operating system reports it.
 */
export type PrinterState = "ready" | "busy" | "error" | "unknown";

/**
 * One printer for the staff queue: its health and its work.
 */
export type PrinterView = {
  name: string;
  state: PrinterState;
  reason: string | null;
  os_queue: number | null;
  pages_printed: number;
  jobs_done: number;
  jobs_in_printer: number;
  last_printed_at: number | null;
  /**
   * In error, on a station gone offline while holding jobs, or holding an
   * overdue job (`lifecycle::overdue_sql`): staff should look.
   */
  stalled: boolean;
  /**
   * Since when it has been stalled, while it is.
   */
  stalled_since: number | null;
};

/**
 * What a print queued.
 */
export type Queued = {
  ok: boolean;
  jobs: number;
  pages: number;
  status: JobStatus;
};

/**
 * A move staff make on a job from the queue.
 */
export type StaffMove = "approve" | "cancel" | "reprint" | "pin";

/**
 * One station for the staff queue.
 */
export type StationView = {
  name: string;
  online: boolean;
  version: string | null;
  last_seen: number | null;
  /**
   * The rooms it prints, as configured; empty for every room no other
   * station names.
   */
  rooms: Array<string>;
  /**
   * Those of its rooms no contestant of the contest sits in, a misspelling
   * perhaps.
   */
  empty_rooms: Array<string>;
  printers: Array<PrinterView>;
};

/**
 * The stations with the jobs waiting and the rooms nobody prints.
 */
export type Stations = {
  data: Array<StationView>;
  /**
   * Jobs queued and not yet taken by a printer.
   */
  pending_jobs: number;
  /**
   * Jobs awaiting approval.
   */
  approval_jobs: number;
  /**
   * Failed jobs nobody has sent again or canceled.
   */
  failed_jobs: number;
  /**
   * Of the pending jobs, those no online station with a working printer
   * would take, by room; empty when no contest was asked about.
   */
  unserved_jobs: Array<UnservedJobs>;
  /**
   * The contest's rooms with contestants, as the seat plan spells them.
   */
  rooms: Array<string>;
  /**
   * The contest's rooms no station prints for; none when no contest was
   * asked about.
   */
  unserved_rooms: Array<string> | null;
};

/**
 * The contest's printing at a glance, for the staff's sidebar.
 */
export type Summary = {
  enabled: boolean;
  /**
   * Jobs queued or awaiting approval.
   */
  waiting: number;
};

/**
 * The waiting jobs of one room that no station would take.
 */
export type UnservedJobs = {
  /**
   * None for contestants with no room.
   */
  room: string | null;
  jobs: number;
  /**
   * The oldest of them, at most [`UNSERVED_IDS`], to send elsewhere.
   */
  job_ids: Array<number>;
};

/** What each route answers with, and the body it reads. */
export interface Routes {
  'POST /api/plugins/print/contests/{contest_id}/submissions/{submission_id}': {
    answer: Queued;
  };
  'POST /api/plugins/print/contests/{contest_id}/jobs': {
    answer: Queued;
    body: ArbitraryJobRequest;
  };
  'GET /api/plugins/print/contests/{contest_id}/settings': {
    answer: ContestSettings;
  };
  'GET /api/plugins/print/jobs/mine': {
    answer: Data<Array<JobRow>>;
  };
  'GET /api/plugins/print/admin/jobs': {
    answer: JobPage;
  };
  'POST /api/plugins/print/admin/jobs/{id}/approve': {
    answer: Moved;
  };
  'POST /api/plugins/print/admin/jobs/{id}/reprint': {
    answer: Moved;
  };
  'POST /api/plugins/print/admin/jobs/{id}/cancel': {
    answer: Moved;
  };
  'GET /api/plugins/print/admin/jobs/{id}': {
    answer: Data<JobWithSource>;
  };
  'POST /api/plugins/print/admin/jobs/{id}/pin': {
    answer: Moved;
    body: PinRequest;
  };
  'GET /api/plugins/print/admin/stations': {
    answer: Stations;
  };
  'GET /api/plugins/print/contests/{contest_id}/summary': {
    answer: Summary;
  };
}
