// process.binding: Node 22's allow list (internal/bootstrap/realm), DEP0111 for the deprecated
// names, the legacy natives and util wrappers, and the internal bindings this runtime can back.
// A member it cannot back keeps Node's name and type and throws ERR_PI_UNSUPPORTED when used.
const { getSystemErrorMap, errnoOf } = require("internal/errors");

const ALLOWED = new Set(["buffer", "cares_wrap", "config", "constants", "contextify", "fs", "fs_event_wrap", "icu",
  "inspector", "js_stream", "os", "pipe_wrap", "process_wrap", "spawn_sync", "stream_wrap", "tcp_wrap", "tls_wrap",
  "tty_wrap", "udp_wrap", "uv", "zlib"]);
const DEPRECATED = new Set(["async_wrap", "crypto", "http_parser", "signal_wrap", "url", "v8"]);

// Node's members of each binding in order; a leading "." marks a value rather than a function.
const MEMBERS = {
  async_wrap: "setupHooks setCallbackTrampoline pushAsyncContext popAsyncContext executionAsyncResource " +
    "clearAsyncIdStack queueDestroyAsyncId setPromiseHooks getPromiseHooks registerDestroyHook .async_hook_fields " +
    ".async_id_fields .execution_async_resources .async_ids_stack .constants .Providers",
  buffer: "atob btoa byteLengthUtf8 copy compare compareOffset fill indexOfBuffer indexOfNumber indexOfString " +
    "copyArrayBuffer createUnsafeArrayBuffer swap16 swap32 swap64 isUtf8 isAscii .kMaxLength .kStringMaxLength " +
    "asciiSlice base64Slice base64urlSlice latin1Slice hexSlice ucs2Slice utf8Slice base64Write base64urlWrite " +
    "hexWrite ucs2Write asciiWriteStatic latin1WriteStatic utf8WriteStatic",
  cares_wrap: "getaddrinfo getnameinfo canonicalizeIP convertIpv6StringToBuffer strerror .AF_INET .AF_INET6 " +
    ".AF_UNSPEC .AI_ADDRCONFIG .AI_ALL .AI_V4MAPPED .DNS_ORDER_VERBATIM .DNS_ORDER_IPV4_FIRST .DNS_ORDER_IPV6_FIRST " +
    "GetAddrInfoReqWrap GetNameInfoReqWrap QueryReqWrap ChannelWrap",
  contextify: "makeContext ContextifyScript compileFunction startSigintWatchdog stopSigintWatchdog " +
    "watchdogHasPendingSigint measureMemory compileFunctionForCJSLoader containsModuleSyntax .constants",
  crypto: "AESCipherJob .kKeyVariantAES_CTR_128 .kKeyVariantAES_CTR_192 .kKeyVariantAES_CTR_256 " +
    ".kKeyVariantAES_CBC_128 .kKeyVariantAES_CBC_192 .kKeyVariantAES_CBC_256 .kKeyVariantAES_GCM_128 " +
    ".kKeyVariantAES_GCM_192 .kKeyVariantAES_GCM_256 .kKeyVariantAES_KW_128 .kKeyVariantAES_KW_192 " +
    ".kKeyVariantAES_KW_256 CipherBase getSSLCiphers getCiphers publicEncrypt privateDecrypt privateEncrypt " +
    "publicDecrypt getCipherInfo .kWebCryptoCipherEncrypt .kWebCryptoCipherDecrypt DiffieHellman DiffieHellmanGroup " +
    "statelessDH DhKeyPairGenJob DHKeyExportJob DHBitsJob DsaKeyPairGenJob ECDH ECDHConvertKey getCurves ECDHBitsJob " +
    "EcKeyPairGenJob ECKeyExportJob .OPENSSL_EC_NAMED_CURVE .OPENSSL_EC_EXPLICIT_CURVE Hash getHashes " +
    "getCachedAliases oneShotDigest HashJob internalVerifyIntegrity HKDFJob Hmac HmacJob NidKeyPairGenJob " +
    "SecretKeyGenJob KeyObjectHandle .kWebCryptoKeyFormatRaw .kWebCryptoKeyFormatPKCS8 .kWebCryptoKeyFormatSPKI " +
    ".kWebCryptoKeyFormatJWK .EVP_PKEY_ED25519 .EVP_PKEY_ED448 .EVP_PKEY_X25519 .EVP_PKEY_X448 .kKeyEncodingPKCS1 " +
    ".kKeyEncodingPKCS8 .kKeyEncodingSPKI .kKeyEncodingSEC1 .kKeyFormatDER .kKeyFormatPEM .kKeyFormatJWK " +
    ".kKeyTypeSecret .kKeyTypePublic .kKeyTypePrivate .kSigEncDER .kSigEncP1363 createNativeKeyObjectClass " +
    "PBKDF2Job RandomBytesJob RandomPrimeJob CheckPrimeJob RsaKeyPairGenJob RSAKeyExportJob RSACipherJob " +
    ".kKeyVariantRSA_SSA_PKCS1_v1_5 .kKeyVariantRSA_PSS .kKeyVariantRSA_OAEP SecureContext " +
    "getBundledRootCertificates getSystemCACertificates getExtraCACertificates resetRootCertStore " +
    "getUserRootCertificates startLoadingCertificatesOffThread Sign SignJob .kSignJobModeSign .kSignJobModeVerify " +
    ".RSA_PKCS1_PSS_PADDING certVerifySpkac certExportPublicKey certExportChallenge timingSafeEqual setEngine " +
    "getFipsCrypto setFipsCrypto testFipsCrypto .kCryptoJobAsync .kCryptoJobSync secureBuffer secureHeapUsed " +
    "getOpenSSLSecLevelCrypto Verify parseX509 .X509_CHECK_FLAG_ALWAYS_CHECK_SUBJECT " +
    ".X509_CHECK_FLAG_NEVER_CHECK_SUBJECT .X509_CHECK_FLAG_NO_WILDCARDS .X509_CHECK_FLAG_NO_PARTIAL_WILDCARDS " +
    ".X509_CHECK_FLAG_MULTI_LABEL_WILDCARDS .X509_CHECK_FLAG_SINGLE_LABEL_SUBDOMAINS ScryptJob",
  fs: "getFormatOfExtensionlessFile access close existsSync open openFileHandle read readFileUtf8 readBuffers " +
    "fdatasync fsync rename ftruncate rmdir mkdir readdir internalModuleStat stat lstat fstat statfs link symlink " +
    "readlink unlink writeBuffer writeBuffers writeString writeFileUtf8 realpath copyFile chmod fchmod chown fchown " +
    "lchown utimes futimes lutimes mkdtemp cpSyncCheckPaths cpSyncOverrideFile cpSyncCopyDir StatWatcher " +
    "legacyMainResolve .kFsStatsFieldsNumber FSReqCallback FileHandle .kUsePromises .statValues .bigintStatValues " +
    ".statFsValues .bigintStatFsValues",
  fs_event_wrap: "FSEvent",
  icu: "getStringWidth icuErrName transcode getConverter decode hasConverter",
  inspector: "consoleCall setConsoleExtensionInstaller callAndPauseOnStart open url waitForDebugger " +
    "asyncTaskScheduled asyncTaskCanceled asyncTaskStarted asyncTaskFinished registerAsyncHook isEnabled " +
    "emitProtocolEvent setupNetworkTracking putNetworkResource .console Connection MainThreadConnection",
  js_stream: "JSStream",
  os: "getHostname getLoadAvg getUptime getTotalMem getFreeMem getCPUs getInterfaceAddresses getHomeDirectory " +
    "getUserInfo setPriority getPriority getAvailableParallelism getOSInformation .isBigEndian",
  pipe_wrap: "Pipe PipeConnectWrap .constants",
  process_wrap: "Process",
  signal_wrap: "Signal",
  spawn_sync: "spawn",
  stream_wrap: "ShutdownWrap WriteWrap .kReadBytesOrError .kArrayBufferOffset .kBytesWritten .kLastWriteWasAsync " +
    ".streamBaseState",
  tcp_wrap: "TCP TCPConnectWrap .constants",
  tls_wrap: "wrap .HAVE_SSL_TRACE TLSWrap",
  tty_wrap: "isTTY TTY",
  udp_wrap: "UDP SendWrap .constants",
  url: "domainToASCII domainToUnicode format getOrigin parse pathToFileURL update canParse .urlComponents",
  v8: ".heapStatisticsBuffer .heapCodeStatisticsBuffer .heapSpaceStatisticsBuffer cachedDataVersionTag " +
    "setHeapSnapshotNearHeapLimit updateHeapStatisticsBuffer updateHeapCodeStatisticsBuffer getCppHeapStatistics " +
    ".kHeapSpaces updateHeapSpaceStatisticsBuffer .kTotalHeapSizeIndex .kTotalHeapSizeExecutableIndex " +
    ".kTotalPhysicalSizeIndex .kTotalAvailableSize .kUsedHeapSizeIndex .kHeapSizeLimitIndex .kMallocedMemoryIndex " +
    ".kPeakMallocedMemoryIndex .kDoesZapGarbageIndex .kNumberOfNativeContextsIndex .kNumberOfDetachedContextsIndex " +
    ".kTotalGlobalHandlesSizeIndex .kUsedGlobalHandlesSizeIndex .kExternalMemoryIndex .kCodeAndMetadataSizeIndex " +
    ".kBytecodeAndMetadataSizeIndex .kExternalScriptSourceSizeIndex .kCPUProfilerMetaDataSizeIndex .kSpaceSizeIndex " +
    ".kSpaceUsedSizeIndex .kSpaceAvailableSizeIndex .kPhysicalSpaceSizeIndex setFlagsFromString " +
    "isStringOneByteRepresentation GCProfiler .detailLevel",
  zlib: "Zlib BrotliEncoder BrotliDecoder ZstdCompress ZstdDecompress crc32 .ZLIB_VERSION",
};

// libuv's UV_ERRNO_MAP order, which Node's uv binding follows.
const UV_NAMES = ("E2BIG EACCES EADDRINUSE EADDRNOTAVAIL EAFNOSUPPORT EAGAIN EAI_ADDRFAMILY EAI_AGAIN EAI_BADFLAGS " +
  "EAI_BADHINTS EAI_CANCELED EAI_FAIL EAI_FAMILY EAI_MEMORY EAI_NODATA EAI_NONAME EAI_OVERFLOW EAI_PROTOCOL " +
  "EAI_SERVICE EAI_SOCKTYPE EALREADY EBADF EBUSY ECANCELED ECHARSET ECONNABORTED ECONNREFUSED ECONNRESET " +
  "EDESTADDRREQ EEXIST EFAULT EFBIG EHOSTUNREACH EINTR EINVAL EIO EISCONN EISDIR ELOOP EMFILE EMSGSIZE ENAMETOOLONG " +
  "ENETDOWN ENETUNREACH ENFILE ENOBUFS ENODEV ENOENT ENOMEM ENONET ENOPROTOOPT ENOSPC ENOSYS ENOTCONN ENOTDIR " +
  "ENOTEMPTY ENOTSOCK ENOTSUP EOVERFLOW EPERM EPIPE EPROTO EPROTONOSUPPORT EPROTOTYPE ERANGE EROFS ESHUTDOWN ESPIPE " +
  "ESRCH ETIMEDOUT ETXTBSY EXDEV UNKNOWN EOF ENXIO EMLINK EHOSTDOWN EREMOTEIO ENOTTY EFTYPE EILSEQ ESOCKTNOSUPPORT " +
  "ENODATA EUNATCH ENOEXEC").split(" ");

const TRACE = { B: 66, E: 69, COMPLETE: 88, INSTANT: 73, ASYNC_BEGIN: 83, ASYNC_STEP_INTO: 84, ASYNC_STEP_PAST: 112,
  ASYNC_END: 70, NESTABLE_ASYNC_BEGIN: 98, NESTABLE_ASYNC_END: 101, NESTABLE_ASYNC_INSTANT: 110, FLOW_BEGIN: 115,
  FLOW_STEP: 116, FLOW_END: 102, METADATA: 77, COUNTER: 67, SAMPLE: 80, CREATE_OBJECT: 78, SNAPSHOT_OBJECT: 79,
  DELETE_OBJECT: 68, MEMORY_DUMP: 118, MARK: 82, CLOCK_SYNC: 99, ENTER_CONTEXT: 40, LEAVE_CONTEXT: 41, LINK_IDS: 61 };

function nullObject(entries) {
  return Object.assign(Object.create(null), entries);
}

function uvValue(name) {
  if (name === "UNKNOWN") return -4094;
  if (name === "EOF") return -4095;
  return errnoOf(name);
}

const IMPLEMENTED = {
  constants: () => nullObject({
    os: nullObject(require("os").constants),
    fs: nullObject(require("fs").constants),
    crypto: nullObject(require("crypto").constants),
    zlib: nullObject(require("zlib").constants),
    trace: nullObject(Object.fromEntries(Object.entries(TRACE).map(([key, value]) => [
      `TRACE_EVENT_PHASE_${{ B: "BEGIN", E: "END" }[key] || key}`, value]))),
    internal: nullObject({ EXTENSIONLESS_FORMAT_JAVASCRIPT: 0, EXTENSIONLESS_FORMAT_WASM: 1 }),
  }),
  uv: () => {
    const map = () => new Map(UV_NAMES.map((name) => [uvValue(name), getSystemErrorMap().get(uvValue(name))]));
    const binding = {
      errname(err) {
        if (!(err < 0)) throw internal.unsupported("process.binding('uv').errname with a non-negative number");
        return getSystemErrorMap().get(err | 0)?.[0] ?? `Unknown system error ${err | 0}`;
      },
    };
    for (const name of UV_NAMES) binding[`UV_${name}`] = uvValue(name);
    binding.getErrorMap = function getErrorMap() {
      return map();
    };
    binding.getErrorMessage = function getErrorMessage(err) {
      return getSystemErrorMap().get(err | 0)?.[1] ?? `Unknown system error ${err | 0}`;
    };
    return binding;
  },
  config: () => ({
    isDebugBuild: false,
    openSSLIsBoringSSL: false,
    hasOpenSSL: true,
    fipsMode: false,
    hasIntl: true,
    hasTracing: false,
    hasNodeOptions: true,
    hasInspector: process.features.inspector,
    noBrowserGlobals: false,
    bits: ["x64", "arm64", "ppc64", "s390x", "riscv64", "loong64", "mips64el"].includes(process.arch) ? 64 : 32,
    getDefaultLocale: function getDefaultLocale() {
      return Intl.DateTimeFormat().resolvedOptions().locale;
    },
  }),
  tcp_wrap: { constants: () => ({ SOCKET: 0, SERVER: 1, UV_TCP_IPV6ONLY: 1, UV_TCP_REUSEPORT: 2 }) },
  pipe_wrap: { constants: () => ({ SOCKET: 0, SERVER: 1, IPC: 2, UV_READABLE: 1, UV_WRITABLE: 2 }) },
  udp_wrap: { constants: () => ({ UV_UDP_IPV6ONLY: 1, UV_UDP_REUSEADDR: 4, UV_UDP_REUSEPORT: 64 }) },
  stream_wrap: { kReadBytesOrError: () => 0, kArrayBufferOffset: () => 1, kBytesWritten: () => 2,
    kLastWriteWasAsync: () => 3 },
  tty_wrap: {
    isTTY: () => function isTTY(fd) {
      return require("tty").isatty(fd);
    },
  },
  http_parser() {
    const { HTTPParser, ConnectionsList, methods, allMethods } = require("internal/http_parser");
    return { HTTPParser, ConnectionsList, methods, allMethods };
  },
  url: {
    domainToASCII: () => function domainToASCII(input) {
      return require("url").domainToASCII(`${input}`);
    },
    domainToUnicode: () => function domainToUnicode(input) {
      return require("url").domainToUnicode(`${input}`);
    },
    canParse: () => function canParse(input, base) {
      return base === undefined ? URL.canParse(`${input}`) : URL.canParse(`${input}`, `${base}`);
    },
  },
  zlib: {
    crc32: () => function crc32(data, value) {
      return require("zlib").crc32(data, value);
    },
  },
};

const LEGACY = {
  // The public built-in modules with this runtime's sources; Node also lists its internal/ ones.
  natives() {
    const result = {};
    for (const name of native.builtins.list().sort()) result[name] = native.builtins.source(name, false);
    result.configs = undefined;
    return result;
  },
  util() {
    // In the order Node's util.types yields them.
    const names = ["isArrayBuffer", "isAsyncFunction", "isDataView", "isDate", "isExternal", "isMap", "isMapIterator",
      "isNativeError", "isPromise", "isRegExp", "isSet", "isSetIterator", "isAnyArrayBuffer", "isArrayBufferView",
      "isTypedArray", "isUint8Array"];
    const { types } = require("util");
    return Object.fromEntries(names.map((name) => [name, types[name]]));
  },
};

// Bindings large enough for a file of their own.
const PARTS = { buffer: "internal/process_binding_buffer", os: "internal/process_binding_os",
  cares_wrap: "internal/process_binding_dns" };

function unsupportedMember(binding, name, isFunction) {
  const api = `process.binding('${binding}').${name}`;
  if (isFunction) {
    return { value: { [name]() {
      throw internal.unsupported(api);
    } }[name], writable: true, enumerable: true, configurable: true };
  }
  return { get() {
    throw internal.unsupported(api);
  }, enumerable: true, configurable: true };
}

// Node builds each binding from its own anonymous constructor template.
function create(name) {
  const binding = new ([function () {}][0])();
  const implemented = IMPLEMENTED[name];
  if (typeof implemented === "function") {
    const members = implemented();
    // Node's constants binding is a plain null-prototype object, not a template instance.
    return Object.getPrototypeOf(members) === null ? members : Object.assign(binding, members);
  }
  const parts = Object.hasOwn(PARTS, name) ? require(PARTS[name]) : {};
  for (const member of MEMBERS[name].split(" ")) {
    const isFunction = !member.startsWith(".");
    const key = isFunction ? member : member.slice(1);
    const make = implemented?.[key] ?? parts[key];
    if (make) Object.defineProperty(binding, key, { value: make(), writable: true, enumerable: true, configurable: true });
    else Object.defineProperty(binding, key, unsupportedMember(name, key, isFunction));
  }
  return binding;
}

const bindings = Object.create(null);
function internalBinding(name) {
  bindings[name] ??= create(name);
  return bindings[name];
}

function binding(module) {
  const name = String(module);
  if (DEPRECATED.has(name)) {
    process.emitWarning(`Access to process.binding('${name}') is deprecated.`, "DeprecationWarning", "DEP0111");
    return internalBinding(name);
  }
  if (Object.hasOwn(LEGACY, name)) return LEGACY[name]();
  if (ALLOWED.has(name)) return internalBinding(name);
  throw new Error(`No such module: ${name}`);
}

module.exports = { binding };
