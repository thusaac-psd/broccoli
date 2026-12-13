/**
 * Runs `read` on request, never two at once: a request while one runs
 * queues one more run after it, and any further requests in that time join
 * the queued one. A burst of change events costs at most two reads.
 */
export class Coalescer {
  private running = false;
  private queued = false;
  private stopped = false;
  private readonly read: () => Promise<void>;

  constructor(read: () => Promise<void>) {
    this.read = read;
  }

  request(): void {
    if (this.stopped) return;
    if (this.running) {
      this.queued = true;
      return;
    }
    this.running = true;
    void this.loop();
  }

  stop(): void {
    this.stopped = true;
    this.queued = false;
  }

  private async loop(): Promise<void> {
    do {
      this.queued = false;
      try {
        await this.read();
      } catch {
        // The read keeps its own record of a failure.
      }
    } while (this.queued && !this.stopped);
    this.running = false;
  }
}
