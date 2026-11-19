module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const match = document.title.match(/^\((\d+)\)\s*/);
    if (match) {
      direct = Ferdium.safeParseInt(match[1]);
    } else {
      direct = document.querySelectorAll('[aria-label*="unread message" i]').length;
    }
    Ferdium.setBadge(direct, 0);
  };

  Ferdium.loop(getMessages);
};
