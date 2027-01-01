//go:build js || goindex

package plugin

import (
	"encoding/json"
	"errors"
	"strings"

	"github.com/dop251/goja"
)

type gojaEngine struct {
	vm       *goja.Runtime
	host     jsHost
	handlers *goja.Object
	promises map[int][2]func(any) error

	parse, json, then goja.Callable
}

func newEngine(host jsHost, spec jsSpec) (jsEngine, error) {
	vm := goja.New()
	vm.SetMaxCallStackSize(512)
	e := &gojaEngine{vm: vm, host: host, promises: map[int][2]func(any) error{}}
	v, err := vm.RunString(`(function () {
  return {
    parse: function (s) { return JSON.parse(s); },
    json: function (v) { var s = JSON.stringify(v); return s === undefined ? "null" : s; },
    then: function (p, ok, fail) { Promise.resolve(p).then(ok, fail); }
  };
})()`)
	if err != nil {
		return nil, err
	}
	o := v.ToObject(vm)
	get := func(n string) goja.Callable { f, _ := goja.AssertFunction(o.Get(n)); return f }
	e.parse, e.json, e.then = get("parse"), get("json"), get("then")

	g, console := vm.NewObject(), vm.NewObject()
	for k, v := range spec.Consts {
		_ = g.Set(k, v)
	}
	_ = g.Set("register", e.register)
	parts := map[string]*goja.Object{"console": console}
	for i, path := range spec.Funcs {
		parent, name := g, path
		if part, rest, ok := strings.Cut(path, "."); ok {
			if parts[part] == nil {
				parts[part] = vm.NewObject()
				_ = g.Set(part, parts[part])
			}
			parent, name = parts[part], rest
		}
		_ = parent.Set(name, e.function(i))
	}
	_ = vm.GlobalObject().Set("console", console)
	_ = vm.GlobalObject().Set("glossa", g)
	freeze(vm, g)
	freeze(vm, console)
	return e, nil
}

// freeze makes an object, and the objects it holds, read-only.
func freeze(vm *goja.Runtime, o *goja.Object) {
	for _, k := range o.Keys() {
		if c, ok := o.Get(k).(*goja.Object); ok {
			if _, isFn := goja.AssertFunction(c); !isFn {
				freeze(vm, c)
			}
		}
	}
	f, _ := goja.AssertFunction(vm.Get("Object").ToObject(vm).Get("freeze"))
	_, _ = f(goja.Undefined(), o)
}

func (e *gojaEngine) function(n int) func(goja.FunctionCall) goja.Value {
	return func(call goja.FunctionCall) goja.Value { return e.invoke(n, gojaCall{e, call.Arguments}) }
}

func (e *gojaEngine) invoke(n int, c jsCall) goja.Value {
	var out jsValue
	func() {
		defer func() {
			if p := recover(); p != nil {
				t, ok := p.(*jsThrow)
				if !ok {
					panic(p)
				}
				if t.typeError {
					panic(e.vm.NewTypeError(t.Message))
				}
				panic(e.errorValue(t.jsFault))
			}
		}()
		out = e.host(n, c)
	}()
	switch v := out.(type) {
	case nil:
		return goja.Undefined()
	case jsPromise:
		promise, resolve, reject := e.vm.NewPromise()
		e.promises[int(v)] = [2]func(any) error{resolve, reject}
		return e.vm.ToValue(promise)
	case jsRejected:
		promise, _, reject := e.vm.NewPromise()
		_ = reject(e.errorValue(jsFault(v)))
		return e.vm.ToValue(promise)
	}
	raw, err := json.Marshal(out)
	if err == nil {
		var jv goja.Value
		if jv, err = e.parse(goja.Undefined(), e.vm.ToValue(string(raw))); err == nil {
			return jv
		}
	}
	panic(e.vm.NewGoError(errors.New("That value cannot be used")))
}

func (e *gojaEngine) errorValue(f jsFault) *goja.Object {
	o := e.vm.NewGoError(errors.New(f.Message))
	if f.Code != "" {
		_ = o.Set("code", f.Code)
	}
	if f.Plain {
		_ = o.Set("plain", true)
	}
	return o
}

func (e *gojaEngine) register(call goja.FunctionCall) goja.Value {
	o := call.Argument(0).ToObject(e.vm)
	if e.handlers != nil {
		panic(e.vm.NewTypeError("glossa.register can only be called once"))
	}
	e.handlers = o
	names := []string{}
	for _, k := range o.Keys() {
		if _, ok := goja.AssertFunction(o.Get(k)); ok {
			names = append(names, k)
		}
	}
	e.invoke(fnRegister, gojaCall{e, []goja.Value{e.vm.ToValue(names)}})
	return goja.Undefined()
}

// fault reads what was thrown, or the reason a promise was rejected with.
func fault(v goja.Value) jsFault {
	f := jsFault{Message: v.String()}
	o, ok := v.(*goja.Object)
	if !ok {
		return f
	}
	get := func(n string) goja.Value {
		if p := o.Get(n); p != nil && !goja.IsUndefined(p) && !goja.IsNull(p) {
			return p
		}
		return nil
	}
	if s := get("stack"); s != nil {
		f.Stack = s.String()
	}
	if m := get("message"); m != nil {
		f.Message = m.String()
	}
	if p := get("plain"); p != nil {
		f.Plain = p.ToBoolean()
	}
	if c := get("code"); c != nil {
		f.Code, _ = c.Export().(string)
	}
	return f
}

func ran(err error) jsRan {
	var ie *goja.InterruptedError
	var ex *goja.Exception
	switch {
	case err == nil:
		return jsRan{}
	case errors.As(err, &ie):
		return jsRan{Interrupted: true}
	case errors.As(err, &ex):
		f := fault(ex.Value())
		f.Stack = ex.String()
		return jsRan{Fault: &f}
	}
	return jsRan{Fault: &jsFault{Message: err.Error()}}
}

func (e *gojaEngine) load(filename, code string) jsRan {
	_, err := e.vm.RunScript(filename, code)
	return ran(err)
}

func (e *gojaEngine) call(name string, args []byte, number int) jsRan {
	var h goja.Callable
	if e.handlers != nil {
		h, _ = goja.AssertFunction(e.handlers.Get(name))
	}
	if h == nil {
		return jsRan{NoHandler: true}
	}
	var raws []json.RawMessage
	if err := json.Unmarshal(args, &raws); err != nil {
		return ran(err)
	}
	list := make([]goja.Value, len(raws))
	for i, raw := range raws {
		v, err := e.parse(goja.Undefined(), e.vm.ToValue(string(raw)))
		if err != nil {
			return ran(err)
		}
		list[i] = v
	}
	v, err := h(e.handlers, list...)
	if err != nil {
		return ran(err)
	}
	done := func(ok bool, outcome []byte) {
		e.invoke(fnDone, gojaCall{e, []goja.Value{e.vm.ToValue(number), e.vm.ToValue(ok), e.vm.ToValue(string(outcome))}})
	}
	ok := e.vm.ToValue(func(call goja.FunctionCall) goja.Value {
		s, err := e.json(goja.Undefined(), call.Argument(0))
		if err != nil {
			f := ran(err).Fault
			if f == nil {
				f = &jsFault{Message: err.Error()}
			}
			raw, _ := json.Marshal(f)
			done(false, raw)
		} else {
			done(true, []byte(s.String()))
		}
		return goja.Undefined()
	})
	fail := e.vm.ToValue(func(call goja.FunctionCall) goja.Value {
		raw, _ := json.Marshal(fault(call.Argument(0)))
		done(false, raw)
		return goja.Undefined()
	})
	_, err = e.then(goja.Undefined(), v, ok, fail)
	return ran(err)
}

func (e *gojaEngine) settle(promise int, ok bool, payload []byte) jsRan {
	p, waiting := e.promises[promise]
	if !waiting {
		return jsRan{}
	}
	delete(e.promises, promise)
	if !ok {
		var f jsFault
		_ = json.Unmarshal(payload, &f)
		return ran(p[1](e.errorValue(f)))
	}
	v, err := e.parse(goja.Undefined(), e.vm.ToValue(string(payload)))
	if err != nil {
		return ran(err)
	}
	return ran(p[0](v))
}

func (e *gojaEngine) global(name string, function int) jsRan {
	return ran(e.vm.Set(name, e.function(function)))
}

func (e *gojaEngine) interrupt(on bool) {
	if on {
		e.vm.Interrupt(errTooLong)
	} else {
		e.vm.ClearInterrupt()
	}
}

func (e *gojaEngine) close() {}

type gojaCall struct {
	e    *gojaEngine
	args []goja.Value
}

func (c gojaCall) arg(i int) goja.Value {
	if i < len(c.args) {
		return c.args[i]
	}
	return goja.Undefined()
}

func (c gojaCall) Len() int             { return len(c.args) }
func (c gojaCall) Undefined(i int) bool { return goja.IsUndefined(c.arg(i)) }
func (c gojaCall) Nullish(i int) bool   { return c.Undefined(i) || goja.IsNull(c.arg(i)) }
func (c gojaCall) Str(i int) string     { return c.arg(i).String() }
func (c gojaCall) Bool(i int) bool      { return c.arg(i).ToBoolean() }

func (c gojaCall) JSON(i int) (json.RawMessage, error) {
	s, err := c.e.json(goja.Undefined(), c.arg(i))
	if err != nil {
		return nil, err
	}
	return json.RawMessage(s.String()), nil
}
