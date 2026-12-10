function waitBetweenOrders(signal) {
  return new Promise(resolve => {
    if (signal.aborted) return resolve();
    const timer = setTimeout(done, 2000);
    signal.addEventListener('abort', done, { once: true });
    function done() {
      clearTimeout(timer);
      signal.removeEventListener('abort', done);
      resolve();
    }
  });
}

export async function runBatch(items, { signal, submit, report }) {
  for (let index = 0; index < items.length; index++) {
    if (index && !signal.aborted) {
      report(index, 'waiting');
      await waitBetweenOrders(signal);
    }
    if (signal.aborted) return 'stopped';
    report(index, 'submitting');
    let result;
    try {
      result = await submit(items[index]);
    } catch (error) {
      const state = error.uncertain ? 'pending' : 'failed';
      report(index, state, error.message);
      return state;
    }
    if (result.confirmed !== true) {
      report(index, 'pending', result.message || '请核对订单到账情况。');
      return 'pending';
    }
    report(index, 'bought', result.message);
  }
  return 'complete';
}
