import React from 'react';
import ReactDOM from 'react-dom/client';
import {initUiLocale} from './i18n';
import {getUiLanguage} from './lib/api';

// The interface language first: the app's modules read their words when
// they load, so they load after it is known.
void initUiLocale(getUiLanguage).then(async () => {
  const {default: App} = await import('./App');
  ReactDOM.createRoot(document.getElementById('root') as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
});
