import { useSyncExternalStore } from "react";
import { emptyTutorState, tutorReducer, type TutorAction, type TutorState } from "./tutor";

/**
 * Tutor sessions, conversations and the reply being streamed, kept outside the app store (like
 * the agent logs) so that a fast stream of `tutor:delta` events re-renders only the views that
 * show it.
 */
let state: TutorState = emptyTutorState;
const subs = new Set<() => void>();

export function tutorDispatch(action: TutorAction) {
  const next = tutorReducer(state, action);
  if (next === state) return;
  state = next;
  for (const fn of subs) fn();
}

export function getTutorState(): TutorState {
  return state;
}

function subscribe(cb: () => void) {
  subs.add(cb);
  return () => subs.delete(cb);
}

/** Subscribe to a slice of the tutor state. `select` must return a stable value for unchanged state. */
export function useTutor<T>(select: (s: TutorState) => T): T {
  return useSyncExternalStore(subscribe, () => select(state));
}
