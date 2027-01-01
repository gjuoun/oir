use super::*;
#[test]
fn prelude_bytecode_compiles_once_and_loads() {
    let bytes = prelude_bytecode().expect("prelude bytecode compiles");
    assert!(matches!(bytes, [_, ..]), "bytecode must not be empty");
    let again = prelude_bytecode().expect("cached bytecode");
    assert!(std::ptr::eq(bytes, again), "bytecode compiled once");
    let rt = rquickjs::Runtime::new().expect("runtime");
    let ctx = rquickjs::Context::full(&rt).expect("context");
    ctx.with(|ctx| {
        // SAFETY: bytes come from compile_prelude in this process.
        #[allow(unsafe_code)]
        let module = unsafe { Module::load(ctx.clone(), bytes) }.expect("load prelude bytecode");
        let (_module, _promise) = module.eval().expect("eval prelude module");
        let log_type: String = ctx.eval("typeof globalThis.log").expect("typeof log");
        assert_eq!(log_type, "function");
        let tools_type: String = ctx.eval("typeof globalThis.tools").expect("typeof tools");
        assert_eq!(tools_type, "object");
    });
}
