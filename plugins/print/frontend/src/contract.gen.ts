// Written from the plugin's Rust types: change those, then run its tests with
// WRITE_PLUGIN_CONTRACT=1. The tests fail while the two differ.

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
  display_name: string | null;
  problem_label: string | null;
  submission_id: number | null;
  language: string;
  filename: string;
  pages_est: number | null;
  pages: number | null;
  target_printer: string | null;
  status: JobStatus;
  claimed_by: string | null;
  claimed_printer: string | null;
  error: string | null;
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
  printer: string | null;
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
   * In error, on a station gone offline while holding jobs, or holding a
   * job printing for longer than [`STALL_SECS`]: staff should look.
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
   * The contest's rooms no station prints for; none when no contest was
   * asked about.
   */
  unserved_rooms: Array<string> | null;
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
}
