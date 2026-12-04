import {Icon} from './Icon';
import {strings} from '../i18n';

/**
 * First launch only: the models with the default voice, the audio devices,
 * then whether to use the assistant (and its language model).
 */
export const WIZARD_STEPS = ['setup', 'audio', 'assistant'] as const;
export type WizardStep = (typeof WIZARD_STEPS)[number];

export function StepIndicator({current}: {current: WizardStep}) {
  const t = strings.steps;
  const index = WIZARD_STEPS.indexOf(current);
  return (
    <nav className="steps" aria-label={t.label}>
      <ol>
        {WIZARD_STEPS.map((step, i) => {
          const state = i < index ? 'done' : i === index ? 'current' : 'todo';
          return (
            <li
              key={step}
              className={`step step-${state}`}
              aria-current={state === 'current' ? 'step' : undefined}>
              <span className="step-dot">
                {state === 'done' ? <Icon name="check" size={13} /> : i + 1}
              </span>
              <span className="step-label">{t[step]}</span>
            </li>
          );
        })}
      </ol>
      <span className="visually-hidden">
        {t.stepOf(index + 1, WIZARD_STEPS.length)}
      </span>
    </nav>
  );
}
