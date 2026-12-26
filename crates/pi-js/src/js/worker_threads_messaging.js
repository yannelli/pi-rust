// worker_threads.postMessageToThread, as Node's internal/worker/messaging.js: the main thread
// keeps a port to every thread and forwards messages to their destination, which emits
// 'workerMessage' on its process. Node answers through a SharedArrayBuffer and
// Atomics.waitAsync; here a transferred MessagePort carries the answer back.
// worker_threads loads this module on first use. A child of the main thread shares its control
// port with these messages, so starting a worker costs no extra port.
const { codeError } = require("internal/errors");
const { validateNumber } = require("internal/worker_port_events");
const { MessageChannel } = require("internal/worker_ports");
const { transferItems } = require("internal/worker_clone");

const REGISTER = "registerMainThreadPort";
const UNREGISTER = "unregisterMainThreadPort";
const SEND = "sendMessageToWorker";
const RECEIVE = "receiveMessageFromWorker";

const DELIVERED = 0;
const NO_LISTENERS = 1;
const LISTENER_ERROR = 2;

const info = internal.workerInfo;
const currentThreadId = info ? info.threadId : 0;
const isMainThread = !info;

// Set by worker_threads: on the main thread, the port to each thread; in a worker, its port to
// the main thread.
let threadsPorts;
let mainThreadPort;

function setup(ports, port) {
  threadsPorts = ports;
  mainThreadPort = port;
  return module.exports;
}

function answer(reply, result) {
  try {
    reply.postMessage(result);
  } finally {
    reply.close();
  }
}

function handleMessageFromThread(message) {
  switch (message.type) {
    case REGISTER: {
      const { threadId, port } = message;
      threadsPorts.set(threadId, port);
      // An exiting parent may never send UNREGISTER for its unreferenced workers.
      port.once("close", () => threadsPorts.delete(threadId));
      port.on("message", handleMessageFromThread);
      port.unref();
      break;
    }
    case UNREGISTER:
      threadsPorts.get(message.threadId)?.close();
      threadsPorts.delete(message.threadId);
      break;
    case SEND: {
      const { source, destination, value, transferList, reply } = message;
      sendMessageToWorker(source, destination, value, transferList, reply);
      break;
    }
  }
}

function handleMessageFromMainThread(message) {
  if (message.type === RECEIVE) receiveMessageFromWorker(message.source, message.value, message.reply);
}

function sendMessageToWorker(source, destination, value, transferList, reply) {
  if (destination === 0) return receiveMessageFromWorker(source, value, reply);
  const port = threadsPorts.get(destination);
  if (!port) return answer(reply, NO_LISTENERS);
  port.postMessage({ type: RECEIVE, source, destination, value, reply }, [reply, ...transferItems(transferList)]);
}

function receiveMessageFromWorker(source, value, reply) {
  let response = NO_LISTENERS;
  try {
    if (process.emit("workerMessage", value, source)) response = DELIVERED;
  } catch {
    response = LISTENER_ERROR;
  }
  answer(reply, response);
}

// A worker that starts a worker gives it a port of its own to the main thread.
function createMainThreadPort(threadId) {
  const { port1: toMain, port2: toThread } = new MessageChannel();
  mainThreadPort.postMessage({ type: REGISTER, threadId, port: toMain }, [toMain]);
  return toThread;
}

function destroyMainThreadPort(threadId) {
  mainThreadPort.postMessage({ type: UNREGISTER, threadId });
}

async function postMessageToThread(threadId, value, transferList, timeout) {
  if (typeof transferList === "number" && typeof timeout === "undefined") {
    timeout = transferList;
    transferList = [];
  }
  if (typeof timeout !== "undefined") validateNumber(timeout, "timeout", 0);
  if (threadId === currentThreadId) {
    throw codeError(Error, "ERR_WORKER_MESSAGING_SAME_THREAD", "Cannot sent a message to the same thread");
  }
  const { port1: answers, port2: reply } = new MessageChannel();
  // Like Atomics.waitAsync, waiting for the answer does not keep the event loop alive.
  const result = new Promise((resolve) => {
    let timer;
    answers.once("message", (code) => {
      clearTimeout(timer);
      answers.close();
      resolve(code);
    });
    answers.unref();
    if (timeout === undefined || timeout === Infinity) {
      answers.once("close", () => resolve(NO_LISTENERS));
    } else {
      timer = setTimeout(() => {
        answers.close();
        resolve("timed-out");
      }, timeout);
      timer.unref();
    }
  });
  const message = { type: SEND, source: currentThreadId, destination: threadId, value, transferList, reply };
  try {
    if (isMainThread) handleMessageFromThread(message);
    else {
      message.transferList = transferItems(transferList);
      mainThreadPort.postMessage(message, [reply, ...message.transferList]);
    }
  } catch (error) {
    answers.close();
    reply.close();
    throw error;
  }
  // `then` keeps this module free of the keyword that has a built-in instrumented for async
  // context when it loads.
  return timeout === 0 ? settle("timed-out") : result.then(settle);
}

function settle(response) {
  if (response === "timed-out") {
    throw codeError(Error, "ERR_WORKER_MESSAGING_TIMEOUT", "Sending a message to another thread timed out");
  } else if (response === NO_LISTENERS) {
    throw codeError(Error, "ERR_WORKER_MESSAGING_FAILED", "Cannot find the destination thread or listener");
  } else if (response === LISTENER_ERROR) {
    throw codeError(Error, "ERR_WORKER_MESSAGING_ERRORED", "The destination thread threw an error while processing the message");
  }
}

module.exports = {
  setup,
  createMainThreadPort,
  destroyMainThreadPort,
  handleMessageFromThread,
  handleMessageFromMainThread,
  postMessageToThread,
};
