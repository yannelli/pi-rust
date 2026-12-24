// node:_http_common: the exports of Node's lib/_http_common.js.
const common = require("internal/http_common");

module.exports = {
  _checkInvalidHeaderChar: common.checkInvalidHeaderChar,
  _checkIsHttpToken: common.checkIsHttpToken,
  chunkExpression: common.chunkExpression,
  continueExpression: common.continueExpression,
  CRLF: "\r\n",
  freeParser: common.freeParser,
  methods: common.methods,
  parsers: common.parsers,
  kIncomingMessage: common.kIncomingMessage,
  HTTPParser: common.HTTPParser,
  isLenient: common.isLenient,
  prepareError: common.prepareError,
  kSkipPendingData: common.kSkipPendingData,
};
