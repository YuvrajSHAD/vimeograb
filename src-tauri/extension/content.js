const send = m => { try { chrome.runtime.sendMessage(m); } catch {} };

window.addEventListener('message', e => {
  if (e.source === window && e.data && e.data.__vg === 'eme') send({ t: 'eme', keySystem: e.data.keySystem });
});

const RX = /player\.vimeo\.com\/video\/(\d+)/;
const seen = new Set();
function scan() {
  for (const f of document.querySelectorAll('iframe')) {
    const src = f.src || f.dataset.src || '';
    const m = RX.exec(src);
    if (!m || seen.has(src)) continue;
    seen.add(src);
    send({ t: 'vimeo', id: m[1], src, referer: location.href, title: document.title });
  }
}
let timer;
const start = () => {
  scan();
  new MutationObserver(() => { clearTimeout(timer); timer = setTimeout(scan, 300); })
    .observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ['src'] });
};
start();
