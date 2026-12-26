import type { ArbitraryJobRequest, JobStatus } from './contract.gen';

export type {
  PrinterRef,
  PrinterState,
  JobRow as PrintJob,
  StationView as PrintStation,
  JobStatus as PrintStatus,
  StaffMove,
  PrinterView as StationPrinter,
  Stations as StationsResponse,
  Queued as SubmitResult,
  UnservedJobs,
} from './contract.gen';

/** Pasted code to print in a contest. */
export type ArbitraryJobInput = ArbitraryJobRequest & { contest_id: number };

/** What narrows and orders the staff queue; an empty value narrows nothing. */
export interface AdminJobsQuery {
  page: number;
  per_page: number;
  search?: string;
  sort_by?: string;
  sort_order?: 'asc' | 'desc';
  status?: JobStatus | '';
  contest_id?: string;
  station?: string;
  printer?: string;
  room?: string;
}
