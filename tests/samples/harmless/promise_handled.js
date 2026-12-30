load(id).catch(reject);
load(id).catch((error) => show(error));
  .catch((error) => {
    show(error);
  });
