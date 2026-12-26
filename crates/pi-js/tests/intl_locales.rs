//! Locale validation and conversion order from Node 22.22.2 (ICU 78.2).

use crate::common::*;
use serde_json::json;

#[tokio::test]
async fn private_use_and_variant_limits_match_node() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs(&runtime, &root, r#"
const tags = [
  "en-u-ca-gregory-_-bar", "en-a-foo-!-xx", "en-x-lvariant", "en-x-lvariant-foo",
  "en-x-lvariant-posix", "en-x-private-lvariant-1994", "en-x-lvariant-heploc",
  "en-1994-posix", "en-t-de-posix", "en-t-de-1994-posix", "en-u-kb-x-lvariant-u-kb-yes",
  "sc-SU-x-lvariant-U-VA-POSIX", "en-x-lvariant-a-bc", "und-x-lvariant-u-va-posix"
];
const checked = tag => {
  try {
    return [Intl.getCanonicalLocales(tag)[0], new Intl.ListFormat(tag).resolvedOptions().locale];
  } catch (e) {
    return String(e);
  }
};
const variants = n => "en-" + Array.from({ length: n }, (_, i) => "aa" + String(i).padStart(3, "0")).join("-");
return [tags.map(checked), checked(variants(30))[0] === variants(30), checked(variants(31)) === "RangeError: Invalid language tag: " + variants(31)];
"#).await;
    assert_eq!(
        actual,
        json!([
            [
                "RangeError: Invalid language tag: en-u-ca-gregory-_-bar",
                "RangeError: Invalid language tag: en-a-foo-!-xx",
                "RangeError: Invalid language tag: en-x-lvariant",
                "RangeError: Invalid language tag: en-x-lvariant-foo",
                ["en-u-va-posix", "en-u-va-posix"],
                ["en-1994", "en"],
                ["en-alalc97", "en"],
                ["en-1994-posix", "en"],
                ["en", "en"],
                ["en-t-de-1994-posix", "en"],
                "RangeError: Invalid language tag: en-u-kb-x-lvariant-u-kb-yes",
                ["sc-RU-u-va", "sc"],
                ["en", "en"],
                "RangeError: Invalid language tag: und-x-lvariant-u-va-posix"
            ],
            true,
            true
        ])
    );
}

async fn cold(script: &str) -> serde_json::Value {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    run_cjs(&runtime, &root, script).await
}

#[tokio::test]
async fn option_getters_cannot_poison_cached_list_patterns() {
    let actual = cold(
        r#"
const original = parseInt;
let calls = 0;
let first;
try {
  first = new Intl.ListFormat("fr", {
    get style() {
      globalThis.parseInt = Number.parseInt = () => { calls++; return 0; };
      return "long";
    }
  });
} finally {
  globalThis.parseInt = Number.parseInt = original;
}
return [calls, first.format(["a", "b"]), new Intl.ListFormat("fr").format(["a", "b"])];
"#,
    )
    .await;
    assert_eq!(actual, json!([0, "a et b", "a et b"]));
}

#[tokio::test]
async fn first_use_respects_frozen_intl_and_custom_iterators() {
    let frozen = cold(
        r#"
Object.freeze(Intl);
const descriptor = Object.getOwnPropertyDescriptor(Intl, "ListFormat");
return [descriptor.value === Intl.ListFormat, descriptor.enumerable, new Intl.ListFormat("en").format(["x","y"])];
"#,
    )
    .await;
    assert_eq!(frozen, json!([true, false, "x and y"]));
    let custom = cold(
        r#"
const L = Intl.ListFormat;
const original = Array.prototype[Symbol.iterator];
let formatted;
Array.prototype[Symbol.iterator] = function*() { yield "x"; };
try {
  formatted = new L("en").format(["a","b"]);
} finally {
  Array.prototype[Symbol.iterator] = original;
}
return [formatted, new L("en").resolvedOptions().locale];
"#,
    )
    .await;
    assert_eq!(custom, json!(["x", "en"]));
    let closed = cold(
        r#"
const L = Intl.ListFormat;
let closed = 0;
Object.prototype.return = () => { closed++; return {}; };
try {
  new L("en").format(["x", 1]);
} catch (error) {
  return [String(error), closed];
} finally {
  delete Object.prototype.return;
}
"#,
    )
    .await;
    assert_eq!(closed, json!(["TypeError: Iterable yielded 1 which is not a string", 1]));
}

#[tokio::test]
async fn list_format_uses_the_original_iterator_and_next_method() {
    let result = cold(
        r#"
const out = [];
const format = new Intl.ListFormat("en");
let position, reads = 0;
Object.prototype.return = function() { position = this.next().value; return {}; };
try { format.format(["x", 1, "z"]); } catch (e) { out.push(String(e), position); }
finally { delete Object.prototype.return; }
const proto = Object.getPrototypeOf([][Symbol.iterator]());
const desc = Object.getOwnPropertyDescriptor(proto, "next");
Object.defineProperty(proto, "next", { configurable: true, get() {
  reads++;
  return function () { return Reflect.apply(desc.value, this, []); };
} });
try { out.push(format.format(["a", "b"]), reads); }
finally { Object.defineProperty(proto, "next", desc); }
const it = (function*() { try { yield {}; } finally { out.push("closed"); } })();
const handler = {get() { throw Error("trap"); }};
it.next = new Proxy(it.next, handler);
const iterable = { [Symbol.iterator]: new Proxy(() => it, handler) };
try { format.format(iterable); } catch (e) { out.push(String(e)); }
return out;
"#,
    )
    .await;
    assert_eq!(
        result,
        json!([
            "TypeError: Iterable yielded 1 which is not a string",
            "z",
            "a and b",
            1,
            "closed",
            "TypeError: Iterable yielded #<Object> which is not a string"
        ])
    );
}

#[tokio::test]
async fn invalid_values_close_iterators_without_getters_or_proxy_traps() {
    let log = cold(
        r#"
const log = [];
const tagged = { get [Symbol.toStringTag]() { log.push("tag"); throw Error("tag"); } };
const proxy = new Proxy({}, { getOwnPropertyDescriptor() { log.push("get"); throw Error("get"); } });
const format = new Intl.ListFormat("en");
for (const value of [tagged, proxy, new Proxy([], {}), Object.create(proxy)]) {
  function* source() {
    try { yield value; } finally { log.push("closed"); }
  }
  try { format.format(source()); } catch (err) { log.push(String(err)); }
}
return log;
"#,
    )
    .await;
    assert_eq!(
        log,
        json!([
            "closed",
            "TypeError: Iterable yielded #<Object> which is not a string",
            "closed",
            "TypeError: Iterable yielded #<Object> which is not a string",
            "closed",
            "TypeError: Iterable yielded [object Array] which is not a string",
            "closed",
            "TypeError: Iterable yielded [object Object] which is not a string"
        ])
    );
}

#[tokio::test]
async fn locale_lists_are_validated_before_options() {
    let (_dir, root) = tempdir();
    let (runtime, _capture) = runtime(&root);
    let actual = run_cjs(&runtime, &root, r#"
const out={};
const check=(fn)=>{try{return fn()}catch(e){return e.name+": "+e.message}};
const invalid="zz-invalid-";
for (const name of ["Segmenter","Collator","PluralRules","NumberFormat","DateTimeFormat","ListFormat"]) {
 const ctor=Intl[name]; const list=[];
 const locales={get length(){list.push("length"); return 1},get 0(){list.push("locale");return invalid}};
 const options=new Proxy({}, {get(){list.push("options")}});
 out[name]=[check(()=>new ctor(locales,options)),list,check(()=>ctor.supportedLocalesOf([invalid])),check(()=>ctor.supportedLocalesOf(["en", "iw", "de-DE", "zzz", "es-ES"])),ctor.length];
}
const seen=[];
const left={toString(){seen.push("left");return "a"}},right={toString(){seen.push("right");return "b"}};
const tags=[{toString(){seen.push("tag");return invalid}}];
out.compare=[check(()=>String.prototype.localeCompare.call(left,right,tags)),seen,check(()=>String.prototype.localeCompare.call(null,"b",invalid)),check(()=>"a".localeCompare(Symbol(),invalid)),check(()=>"a".localeCompare("b",null)),check(()=>"a".localeCompare("b",["EN-US",false])),check(()=>"x".localeCompare("x",invalid))];
out.canonical=[Intl.getCanonicalLocales(["EN-us","en-us","iw","zh-hans","no","sh"]), check(()=>Intl.getCanonicalLocales(null)),check(()=>Intl.getCanonicalLocales("zh-InVaLid-")),check(()=>Intl.getCanonicalLocales([1])),check(()=>Intl.getCanonicalLocales(["en-US",invalid]))];
return out;
"#).await;
    let invalid = "RangeError: Invalid language tag: zz-invalid-";
    for name in ["Segmenter", "Collator", "PluralRules", "NumberFormat", "DateTimeFormat", "ListFormat"] {
        assert_eq!(
            actual[name],
            json!([invalid, ["length", "locale"], invalid, ["en", "he", "de-DE", "es-ES"], 0]),
            "{name}"
        );
    }
    assert_eq!(
        actual["compare"],
        json!([
            invalid,
            ["left", "right", "tag"],
            "TypeError: String.prototype.localeCompare called on null or undefined",
            "TypeError: Cannot convert a Symbol value to a string",
            "TypeError: Cannot convert undefined or null to object",
            "TypeError: Language ID should be string or object.",
            invalid
        ])
    );
    assert_eq!(
        actual["canonical"],
        json!([
            ["en-US", "he", "zh-Hans", "no", "sr-Latn"],
            "TypeError: Cannot convert undefined or null to object",
            "RangeError: Invalid language tag: zh-invalid-",
            "TypeError: Language ID should be string or object.",
            invalid
        ])
    );
}
