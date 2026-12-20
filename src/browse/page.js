(_, {kind,limit,origin,title,path}) => {
    // All selectors and operations are fixed. Never execute expressions from page text.
    if (origin && location.origin !== origin) return {error:true};
    if (path && location.pathname !== path) return {error:true};
    if (kind === 'reach') {
        // Only the metric card or a line with an explicit CTR label counts.
        const text = document.body?.innerText || '';
        const match = /(?:Klickrate der Impressionen|Impressions click-through rate)\s*([\d]{1,3}(?:[.,]\d{1,2})?)\s*%/i.exec(text);
        return {ctr:match ? Number(match[1].replace(',','.')) : null};
    }
    if (title && (!document.hasFocus() || document.visibilityState !== 'visible' ||
                  document.title !== title)) return {error:true};
    const clean = (s,n) => (s || '').replace(/\s+/g,' ').trim().slice(0,n);
    const visible = el => el && el.getClientRects().length && getComputedStyle(el).visibility !== 'hidden';
    const name = clean(document.title,120);
    const page = {name, rows:[]};
    if (kind === 'channel') {
        const match = /^\/channel\/(UC[a-zA-Z0-9_-]{22})(?:\/|$)/.exec(location.pathname);
        return {channel:match ? match[1] : null};
    }
    const seen = new Set();
    function add(label,detail,key,metric='') {
        label = clean(label,150);
        if (!label || seen.has(key || label) || page.rows.length >= limit) return;
        seen.add(key || label);
        page.rows.push({label,detail:clean(detail,560),metric:clean(metric,65)});
    }
    const all = selector => [...document.querySelectorAll(selector)].filter(visible);
    if (location.hostname === 'studio.youtube.com') {
        for (const el of all('ytcp-video-row')) {
            const a = el.querySelector('a#video-title, a[href^="/video/"][href*="/edit"]');
            if (!a) continue;
            const views = el.querySelector('.tablecell-views, .metrics-views, [id="views"]');
            const id = /^\/video\/([A-Za-z0-9_-]{11})\/edit\/?$/.exec(a.pathname)?.[1];
            if (!id) continue;
            const size = page.rows.length;
            add(a.innerText || a.title,el.innerText,id,views ? views.innerText + " Aufrufe" : "");
            if (page.rows.length > size) page.rows[size].video = id;
        }
    }
    if (location.hostname === 'www.youtube.com') {
        for (const el of all('ytd-video-renderer, ytd-rich-item-renderer, ytd-grid-video-renderer, ytd-compact-video-renderer')) {
            if (el.querySelector('ytd-ad-slot-renderer, ytd-promoted-video-renderer')) continue;
            const a = el.querySelector('a#video-title, a#video-title-link, a[href^="/watch?"]');
            if (!a || a.pathname !== '/watch') continue;
            const id = new URL(a.href).searchParams.get('v');
            if (!id || !/^[a-zA-Z0-9_-]{11}$/.test(id)) continue;
            const info = el.querySelector('#metadata-line, .yt-content-metadata-view-model');
            add(a.innerText || a.title || a.ariaLabel,el.innerText,id,info?.innerText);
        }
    }
    if (location.hostname === 'x.com') {
        for (const el of all('article[data-testid="tweet"]')) {
            if (el.closest('[data-testid="placementTracking"]')) continue;
            const body = el.querySelector('[data-testid="tweetText"]');
            if (!visible(body)) continue;
            const author = el.querySelector('[data-testid="User-Name"]');
            const stamp = el.querySelector('time')?.dateTime || '';
            add(author?.innerText || body.innerText,body.innerText,stamp + body.innerText);
        }
    }
    if (location.hostname === 'github.com' && location.pathname === '/search') {
        for (const el of all('[data-testid="results-list"] > div, .repo-list-item')) {
            const a = el.querySelector('a[href^="/"]');
            if (a && /^\/[^/]+\/[^/]+$/.test(a.pathname)) {
                const stars = el.querySelector('a[href$="/stargazers"]');
                add(a.innerText || a.pathname.slice(1),el.innerText,a.pathname,stars ? stars.innerText + " Stars" : "");
            }
        }
    }
    if (page.rows.length || kind !== 'page') return page;
    const table = all('table tr, [role="row"]').filter(e=>e.querySelector('td,[role="cell"],[role="gridcell"]'));
    const articles = all('article, [role="article"], main li, [role="main"] li');
    const entries = table.length >= 2 ? table : articles.length >= 2 ? articles : [];
    for (const el of entries) {
        const header = el.querySelector('th,td,h1,h2,h3,[role="heading"],a');
        add(header?.innerText || el.innerText,el.innerText);
    }
    if (!page.rows.length) {
        const root = document.querySelector('article, main, [role="main"]') || document.body;
        // Never read form values, scripts or hidden text.
        const lines = [...root.querySelectorAll('h1,h2,h3,p,pre,li,blockquote')]
            .filter(el=>visible(el) && !el.closest('form,nav,[contenteditable="true"],[aria-hidden="true"]'))
            .map(el=>el.innerText).filter(Boolean);
        if (lines.length) {
            for (const line of lines) add(line.slice(0,75),line);
        } else if (root && !root.querySelector('input, textarea, [contenteditable="true"]')) {
            for (const line of root.innerText.split('\n')) add(line.slice(0,75),line);
        }
    }
    return page;
}