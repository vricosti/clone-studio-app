import type {Destination} from '../components/Rail';

/**
 * Where the window opens once the wizard is done: the Assistant when it is
 * in use with a brain ready (the backend's `get_assistant_ready`, which
 * already says no when the user declined it), else Generate if a voice
 * exists, otherwise Voices. `null` when something already chose a
 * destination while the app was loading (the assistant's `show_view`, the
 * user): that choice is never overridden.
 */
export function launchDestination(input: {
  assistantReady: boolean;
  hasVoices: boolean;
  alreadyChosen: boolean;
}): Destination | null {
  if (input.alreadyChosen) return null;
  if (input.assistantReady) return 'assistant';
  return input.hasVoices ? 'generate' : 'voices';
}
