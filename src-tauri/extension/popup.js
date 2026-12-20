const APP = 'http://127.0.0.1:47653';
const $ = s => document.querySelector(s);
const el = (t, c, x) => { const e = document.createElement(t); if (c) e.className = c; if (x) e.textContent = x; return e; };
const call = async (p, body) =>
  (await fetch(APP + p, body ? { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) } : {})).json();
const isDrm = ks => !!ks && !/clearkey/i.test(ks);
const ksName = ks => /widevine/i.test(ks) ? 'Widevine' : /playready/i.test(ks) ? 'PlayReady' : /fps|fairplay/i.test(ks) ? 'FairPlay' : ks;

(async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const k = 'tab' + tab.id;
  const s = (await chrome.storage.session.get(k))[k] || { vimeo: {}, streams: {}, eme: {} };
  let online = false;
  try { online = (await call('/ping')).ok; } catch {}
  $('#conn').textContent = online ? 'App connected' : 'App not running';
  $('#conn').className = online ? 'on' : 'off';

  if (Object.values(s.eme).some(isDrm)) {
    const ks = Object.values(s.eme).find(isDrm);
    $('#banner').append(el('div', 'note', `This page asks the browser for ${ksName(ks)} DRM. Protected video can’t be saved.`));
  }

  const items = [
    ...Object.values(s.vimeo).map(v => ({ label: 'Vimeo video ' + v.id, sub: v.title || '', url: v.src, referer: v.referer, eme: s.eme[v.id] })),
    ...Object.values(s.streams).slice(-4).map(x => {
      let name = ''; try { name = new URL(x.url).pathname.split('/').pop(); } catch {}
      return { label: (/\.mpd/.test(x.url) ? 'DASH' : 'HLS') + ' stream', sub: name, url: x.url, referer: tab.url, eme: s.eme.page };
    }),
  ];

  if (!items.length) $('#list').append(el('p', 'empty', 'No video found on this page yet. Press play on the video, then open this again.'));

  for (const it of items) {
    const card = el('div', 'item');
    const sub = el('div', 'sub', it.sub), status = el('div', 'status'), btn = el('button', '', 'Download');
    const set = (cls, txt) => { status.className = 'status ' + cls; status.textContent = txt; };
    const drmNow = isDrm(it.eme);
    const apply = p => {
      if (p && p.title) sub.textContent = p.title;
      if (drmNow) { set('bad', `DRM in use (${ksName(it.eme)}). Can’t be downloaded.`); btn.disabled = true; }
      else if (!online) { set('', 'Open the VimeoGrab app to check this video.'); btn.disabled = true; }
      else if (!p) set('', 'Checking…');
      else if (p.drm) { set('bad', 'DRM protected. Can’t be downloaded.'); btn.disabled = true; }
      else if (p.ok) set('ok', 'No DRM' + (p.height ? `, up to ${p.height}p` : ''));
      else set('warn', p.error || 'Couldn’t read this video.');
    };
    btn.onclick = async () => {
      btn.disabled = true; btn.textContent = 'Sending…';
      try { await call('/download', { url: it.url, referer: it.referer }); btn.textContent = 'Sent to app'; }
      catch { btn.textContent = 'Failed. Is the app running?'; btn.disabled = false; }
    };
    card.append(el('div', 'name', it.label), sub, status, btn);
    $('#list').append(card);
    apply(null);
    if (online && !drmNow) call('/probe', { url: it.url, referer: it.referer }).then(apply).catch(() => apply({ ok: false, error: 'Check failed.' }));
  }
})();
