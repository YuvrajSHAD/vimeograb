const key = t => 'tab' + t;
const blank = () => ({ vimeo: {}, streams: {}, eme: {} });
let queue = Promise.resolve();

function update(tab, fn) {
  if (tab == null || tab < 0) return;
  queue = queue.then(async () => {
    const k = key(tab);
    const s = (await chrome.storage.session.get(k))[k] || blank();
    fn(s);
    await chrome.storage.session.set({ [k]: s });
    const n = Object.keys(s.vimeo).length + Object.keys(s.streams).length;
    chrome.action.setBadgeText({ tabId: tab, text: n ? String(n) : '' });
    chrome.action.setBadgeBackgroundColor({ color: '#1f4fff' });
  }).catch(() => {});
}

chrome.runtime.onMessage.addListener((m, sender) => {
  const tab = sender.tab && sender.tab.id;
  if (m.t === 'vimeo') {
    update(tab, s => { s.vimeo[m.id] = { id: m.id, src: m.src, referer: m.referer, title: m.title }; });
  } else if (m.t === 'eme') {
    const id = (/player\.vimeo\.com\/video\/(\d+)/.exec(sender.url || '') || [])[1] || 'page';
    update(tab, s => { s.eme[id] = m.keySystem; });
  }
});

chrome.webRequest.onBeforeRequest.addListener(d => {
  if (d.tabId < 0 || /vimeo(cdn)?\.com/.test(d.url)) return;
  update(d.tabId, s => { s.streams[d.url.split('?')[0]] = { url: d.url }; });
}, { urls: ['*://*/*.m3u8*', '*://*/*.mpd*'] });

chrome.tabs.onUpdated.addListener((tab, info) => {
  if (info.status === 'loading' && info.url) update(tab, s => { s.vimeo = {}; s.streams = {}; s.eme = {}; });
});
chrome.tabs.onRemoved.addListener(t => chrome.storage.session.remove(key(t)));
