package meaning

import (
	"bytes"
	"fmt"
	"math/rand"
	"testing"
)

// tinyBERT is a random two-layer encoder in the model-file format.
func tinyBERT(t *testing.T, drop string) []byte {
	t.Helper()
	r := rand.New(rand.NewSource(1))
	const d, ffn = 8, 16
	vocab := []string{"[PAD]", "[UNK]", "[CLS]", "[SEP]", "love", "joy", "bread"}
	var ts []NamedTensor
	add := func(name string, shape ...int) {
		if name == drop {
			return
		}
		n := 1
		for _, s := range shape {
			n *= s
		}
		data := make([]float32, n)
		for i := range data {
			data[i] = float32(r.NormFloat64() * 0.3)
		}
		ts = append(ts, NamedTensor{Tensor{name, shape}, data})
	}
	add("embeddings.word_embeddings.weight", len(vocab), d)
	add("embeddings.position_embeddings.weight", 16, d)
	add("embeddings.token_type_embeddings.weight", 2, d)
	add("embeddings.LayerNorm.weight", d)
	add("embeddings.LayerNorm.bias", d)
	for l := range 2 {
		p := fmt.Sprintf("encoder.layer.%d.", l)
		for _, n := range []string{"attention.self.query", "attention.self.key", "attention.self.value", "attention.output.dense"} {
			add(p+n+".weight", d, d)
			add(p+n+".bias", d)
		}
		add(p+"intermediate.dense.weight", ffn, d)
		add(p+"intermediate.dense.bias", ffn)
		add(p+"output.dense.weight", d, ffn)
		add(p+"output.dense.bias", d)
		for _, n := range []string{"attention.output.LayerNorm", "output.LayerNorm"} {
			add(p+n+".weight", d)
			add(p+n+".bias", d)
		}
	}
	var buf bytes.Buffer
	if err := WriteBERT(&buf, Header{Name: "tiny", Dim: d}, BERTConfig{Layers: 2, Heads: 2, Eps: 1e-12, MaxLen: 16}, vocab, ts); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}
