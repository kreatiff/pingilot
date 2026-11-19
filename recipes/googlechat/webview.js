module.exports = (Ferdium) => {
  const getMessages = () => {
    let direct = 0;
    const match = document.title.match(/^\((\d+)\)\s*/);
    if (match) {
      direct = Ferdium.safeParseInt(match[1]);
    }
    const indirect = document.querySelectorAll('[data-is-unread="true"]').length;
    Ferdium.setBadge(direct, indirect);
  };

  Ferdium.loop(getMessages);
};
