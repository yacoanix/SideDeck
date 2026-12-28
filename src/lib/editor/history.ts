/** Undo and redo over snapshots of the pages, for the session only. */

export const MAX_STEPS = 100;

export class History {
  #past: string[] = [];
  #future: string[] = [];
  #current = "";
  /** Identifies the field being typed in: further changes from it belong to the same step. */
  #key: unknown = null;

  get canUndo(): boolean {
    return this.#past.length > 0;
  }

  get canRedo(): boolean {
    return this.#future.length > 0;
  }

  reset(state: string): void {
    this.#past = [];
    this.#future = [];
    this.#current = state;
    this.#key = null;
  }

  /** Notes the state after a change; `false` when nothing changed. */
  record(state: string, key: unknown = null): boolean {
    if (state === this.#current) return false;
    if (key === null || key !== this.#key) {
      this.#past.push(this.#current);
      if (this.#past.length > MAX_STEPS) this.#past.shift();
    }
    this.#key = key;
    this.#current = state;
    this.#future = [];
    return true;
  }

  /** The next change starts a step of its own (the field lost the focus). */
  seal(): void {
    this.#key = null;
  }

  undo(): string | null {
    const state = this.#past.pop();
    if (state === undefined) return null;
    this.#future.push(this.#current);
    this.#key = null;
    return (this.#current = state);
  }

  redo(): string | null {
    const state = this.#future.pop();
    if (state === undefined) return null;
    this.#past.push(this.#current);
    this.#key = null;
    return (this.#current = state);
  }
}
