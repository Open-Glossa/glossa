package plugin

import (
	"context"
	"runtime"
	"strings"
	"testing"
)

// What both engines must do the same way, beyond what the API's tests cover.

func TestRunawayRecursionFailsTheCallAndNoMore(t *testing.T) {
	r, _ := load(t, `glossa.register({ deep() { function f() { f() } f() }, fine() { return 1 } });`)
	if _, err := call(t, r, "deep", nil); err == nil || r.Stopped() != "" {
		t.Fatal(err, r.Stopped())
	}
	if out, err := call(t, r, "fine", nil); err != nil || out != "1" {
		t.Fatal(out, err)
	}
}

// QuickJS measures its stack from the thread it last ran on, and a goroutine moves between threads.
func TestAnswersArriveWhateverThreadRunsThem(t *testing.T) {
	r, _ := load(t, `glossa.register({ async go() { let n = 0; for (let i = 0; i < 20; i++) n += await one(); return n; } });`)
	done := make(chan struct{})
	r.post(func() {
		addGlobal(r, "one", func(jsCall) jsValue {
			return r.async(func(context.Context) (any, error) { return 1, nil })
		})
		close(done)
	})
	<-done
	for range 20 {
		runtime.Gosched()
		out, err := call(t, r, "go", nil)
		if err != nil || out != "20" {
			t.Fatal(out, err)
		}
	}
}

func TestTextThatIsNotWellFormedCrossesToTheHost(t *testing.T) {
	var logged []string
	r, err := NewRuntime(good(), `glossa.register({ go() { glossa.log("a\uD800b", {}, null, undefined); } });`,
		&Services{Log: func(_, _, msg string) { logged = append(logged, msg) }}, fastLimits())
	if err != nil {
		t.Fatal(err)
	}
	defer r.Close()
	if _, err := r.Call(context.Background(), "go", nil); err != nil {
		t.Fatal(err)
	}
	if want := "a\ufffdb [object Object] null undefined"; len(logged) != 1 || !strings.HasSuffix(logged[0], want) {
		t.Fatalf("%q", logged)
	}
}

func TestAnArgumentThatThrowsWhenReadThrowsInThePlugin(t *testing.T) {
	r, _ := load(t, `glossa.register({ go() { try { glossa.log({ toString() { throw new Error("mine") } }) } catch (e) { return e.message } } });`)
	out, err := call(t, r, "go", nil)
	if err != nil || out != `"mine"` {
		t.Fatal(out, err)
	}
}

func TestAPanicInAHostFunctionStopsOnlyThePlugin(t *testing.T) {
	r, _ := load(t, `glossa.register({ go() { boom(); return 1 } });`)
	done := make(chan struct{})
	r.post(func() {
		addGlobal(r, "boom", func(jsCall) jsValue { panic("host bug") })
		close(done)
	})
	<-done
	if _, err := call(t, r, "go", nil); err == nil || !strings.Contains(err.Error(), "ran into a problem") {
		t.Fatal(err)
	}
}
