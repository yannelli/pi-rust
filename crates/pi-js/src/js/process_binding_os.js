// process.binding('os'): Node's node_os.cc entry points over this runtime's os module. Failing
// calls fill the context object as Node's do and return undefined.
const os = require("os");

function checked(name, read) {
  return () => Object.defineProperty(function (...args) {
    const ctx = args[args.length - 1];
    try {
      return read(...args);
    } catch (error) {
      if (ctx === null || typeof ctx !== "object") throw error;
      Object.assign(ctx, error.info ?? { errno: error.errno, code: error.code, message: error.message, syscall: error.syscall });
      return undefined;
    }
  }, "name", { value: name });
}

function named(name, fn) {
  return () => Object.defineProperty(fn, "name", { value: name });
}

module.exports = {
  getHostname: checked("getHostname", () => os.hostname()),
  getLoadAvg: named("getLoadAvg", (array) => {
    const [one, five, fifteen] = os.loadavg();
    array[0] = one;
    array[1] = five;
    array[2] = fifteen;
  }),
  getUptime: checked("getUptime", () => os.uptime()),
  getTotalMem: named("getTotalMem", () => os.totalmem()),
  getFreeMem: named("getFreeMem", () => os.freemem()),
  getCPUs: named("getCPUs", () => os.cpus().flatMap(({ model, speed, times }) =>
    [model, speed, times.user, times.nice, times.sys, times.idle, times.irq])),
  getInterfaceAddresses: checked("getInterfaceAddresses", () => Object.entries(os.networkInterfaces()).flatMap(
    ([name, entries]) => entries.flatMap((entry) =>
      [name, entry.address, entry.netmask, entry.family, entry.mac, entry.internal, entry.scopeid ?? -1]))),
  getHomeDirectory: checked("getHomeDirectory", () => os.homedir()),
  getUserInfo: checked("getUserInfo", (options) => os.userInfo(options ?? undefined)),
  setPriority: checked("setPriority", (pid, priority) => {
    os.setPriority(pid, priority);
    return 0;
  }),
  getPriority: checked("getPriority", (pid) => os.getPriority(pid)),
  getAvailableParallelism: named("getAvailableParallelism", () => os.availableParallelism()),
  getOSInformation: checked("getOSInformation", () => [os.type(), os.version(), os.release(), os.machine()]),
  isBigEndian: () => os.endianness() === "BE",
};
