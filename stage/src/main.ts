/**
 * Entry: `?demo=<name>` plays a local script (no server); otherwise the
 * page connects to the host with the token from the URL fragment.
 */
import './styles.css';
import {StageApp} from './app';
import {Connection, readToken} from './connection';
import {HttpPasteIO} from './paste';

const mount = document.getElementById('app');
if (mount) {
  const app = new StageApp(mount);
  const demo = new URLSearchParams(location.search).get('demo');
  if (demo !== null && import.meta.env.DEV) {
    // Dev only: the built page served by the host never runs scripted scenes.
    void import('./demo/runner').then(({DemoTransport}) => {
      const transport = new DemoTransport(demo, (m) => app.onMessage(m));
      app.setPasteIO(transport.pasteIO);
      app.connect(transport);
    });
  } else {
    const token = readToken();
    if (!token) app.onStatus('no-token');
    else {
      app.setPasteIO(new HttpPasteIO(token));
      app.connect(new Connection(token, (m) => app.onMessage(m), (s) => app.onStatus(s)));
    }
  }
}
