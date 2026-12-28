// Error toast store keyed by error code (T2.3).
//
// Repeated failures with the same stable error code update one entry instead
// of stacking duplicates; dismissing an entry removes that code so the next
// queued code (if any) becomes visible.

import { formatError, toAppError, type AppError } from "#lib/ipc/index.ts";

export interface ErrorToast {
  readonly id: number;
  readonly code: string;
  readonly messageKey: string;
  readonly message: string;
  readonly count: number;
}

export class ErrorToastStore {
  items = $state<ErrorToast[]>([]);
  private nextId = 1;

  /** Adds an error (normalized to a typed envelope) and returns its toast. */
  push(error: unknown): ErrorToast {
    return this.pushAppError(toAppError(error));
  }

  /** Adds a typed error envelope, merging with an existing toast for its code. */
  pushAppError(error: AppError): ErrorToast {
    const message = formatError(error);
    const existing = this.items.find((item) => item.code === error.code);
    if (existing !== undefined) {
      const updated: ErrorToast = {
        id: existing.id,
        code: existing.code,
        messageKey: error.message_key,
        message,
        count: existing.count + 1,
      };
      this.items = [...this.items.filter((item) => item.code !== error.code), updated];
      return updated;
    }
    const toast: ErrorToast = {
      id: this.nextId,
      code: error.code,
      messageKey: error.message_key,
      message,
      count: 1,
    };
    this.nextId += 1;
    this.items = [...this.items, toast];
    return toast;
  }

  /** Removes the toast for one error code. */
  dismiss(code: string): void {
    this.items = this.items.filter((item) => item.code !== code);
  }

  /** Removes every toast. */
  clear(): void {
    this.items = [];
  }

  /** Most recently raised or updated toast. */
  get latest(): ErrorToast | undefined {
    return this.items[this.items.length - 1];
  }
}

export const errorToasts = new ErrorToastStore();
