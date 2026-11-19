module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const inboxBadge = document.querySelector('.aim .bsU, a[href*="#inbox"] + .bsU, [data-tooltip="Inbox"] .bsU');
    if (inboxBadge) {
      direct = Ferdium.safeParseInt((inboxBadge.textContent || '').replace(/,/g, ''));
    } else {
      const match = document.title.match(/\((\d[\d,]*)\)/);
      if (match) {
        direct = Ferdium.safeParseInt(match[1].replace(/,/g, ''));
      }
    }

    Ferdium.setBadge(direct, 0);
  };

  Ferdium.loop(getMessages);
};
