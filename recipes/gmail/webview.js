module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const inboxLink = document.querySelector('a[href$="#inbox"], a[href*="#inbox"]');
    const inboxRow =
      document.querySelector('.aHS-bnt, [data-tooltip="Inbox"]') ||
      (inboxLink && typeof inboxLink.closest === 'function'
        ? inboxLink.closest('.aim, .TO, .TN')
        : null);
    const inboxBadge =
      (inboxRow && typeof inboxRow.querySelector === 'function'
        ? inboxRow.querySelector('.bsU')
        : null) ||
      document.querySelector('.aHS-bnt .bsU, [data-tooltip="Inbox"] .bsU');

    if (inboxBadge) {
      direct = Ferdium.safeParseInt((inboxBadge.textContent || '').replace(/,/g, ''));
    } else if (!inboxRow) {
      const hash = (window.location && window.location.hash) || '';
      if (!hash || hash === '#inbox' || hash.startsWith('#inbox/')) {
        const match = document.title.match(/\((\d[\d,]*)\)/);
        if (match) {
          direct = Ferdium.safeParseInt(match[1].replace(/,/g, ''));
        }
      }
    }

    Ferdium.setBadge(direct, 0);
  };

  Ferdium.loop(getMessages);
};
