// Package meaning finds passages by meaning (ADR 0030): a small model on this device turns text into
// fingerprints, which are compared. The Rust core runs the models (core/src/meaning).
package meaning

import (
	"bufio"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"strings"
)

// A model file (.glsm) holds an embedding table as 8-bit numbers with one scale per row:
//
//	"GLSM1\n", a little-endian uint32 header length, the header as JSON,
//	the vocabulary as one token per line (header.Vocab lines),
//	header.Rows float32 scales, then header.Rows*header.Dim int8 values.
//
// A row's value i is int8[i] * scale. A BERT model file (kind "bert", used for all-MiniLM-L6-v2)
// starts the same way; then come header.Tensors in order: a 2-D tensor as one float32 scale per row
// followed by its int8 values, anything else as float32 values. The converter (cmd/glossa-models)
// writes both, and core/src/meaning/model.rs reads them.
const magic = "GLSM1\n"

// Header describes a model file.
type Header struct {
	Name    string `json:"name"`    // e.g. potion-base-8M
	Version string `json:"version"` // the original's pinned revision
	Kind    string `json:"kind"`    // static
	Dim     int    `json:"dim"`
	Rows    int    `json:"rows"`
	Vocab   int    `json:"vocab"`
	Licence string `json:"licence"`
}

// Tensor names one tensor of a BERT model file.
type Tensor struct {
	Name  string `json:"name"`
	Shape []int  `json:"shape"`
}

// BERTConfig is the shape of a BERT encoder.
type BERTConfig struct {
	Layers int     `json:"layers"`
	Heads  int     `json:"heads"`
	Eps    float64 `json:"eps"`
	MaxLen int     `json:"max_len"` // most tokens read, [CLS] and [SEP] included
}

type bertHeader struct {
	Header
	BERTConfig
	Tensors []Tensor `json:"tensors"`
}

// NamedTensor is a tensor's name and float32 values, for WriteBERT.
type NamedTensor struct {
	Tensor
	Data []float32
}

// WriteStatic writes a model file from float rows, one per vocabulary token.
func WriteStatic(w io.Writer, h Header, vocab []string, rows [][]float32) error {
	h.Kind, h.Rows, h.Vocab = "static", len(rows), len(vocab)
	if len(rows) != len(vocab) || len(rows) == 0 {
		return errors.New("meaning: one row per token is needed")
	}
	h.Dim = len(rows[0])
	raw, err := json.Marshal(h)
	if err != nil {
		return err
	}
	bw := bufio.NewWriter(w)
	bw.WriteString(magic)
	binary.Write(bw, binary.LittleEndian, uint32(len(raw)))
	bw.Write(raw)
	for _, v := range vocab {
		if strings.Contains(v, "\n") {
			return fmt.Errorf("meaning: token %q has a line break", v)
		}
		bw.WriteString(v + "\n")
	}
	values := make([]int8, 0, len(rows)*h.Dim)
	scales := make([]float32, len(rows))
	for i, row := range rows {
		if len(row) != h.Dim {
			return errors.New("meaning: rows differ in length")
		}
		var top float32
		for _, x := range row {
			top = max(top, float32(math.Abs(float64(x))))
		}
		scales[i] = top / 127
		for _, x := range row {
			q := int8(0)
			if top > 0 {
				q = int8(math.Round(float64(x / scales[i])))
			}
			values = append(values, q)
		}
	}
	binary.Write(bw, binary.LittleEndian, scales)
	binary.Write(bw, binary.LittleEndian, values)
	return bw.Flush()
}

// WriteBERT writes a BERT model file: 2-D tensors in 8 bits, one scale per row, the rest as float32.
func WriteBERT(w io.Writer, h Header, c BERTConfig, vocab []string, tensors []NamedTensor) error {
	bh := bertHeader{Header: h, BERTConfig: c}
	bh.Kind, bh.Vocab = "bert", len(vocab)
	for _, t := range tensors {
		bh.Tensors = append(bh.Tensors, t.Tensor)
	}
	raw, err := json.Marshal(bh)
	if err != nil {
		return err
	}
	bw := bufio.NewWriter(w)
	bw.WriteString(magic)
	binary.Write(bw, binary.LittleEndian, uint32(len(raw)))
	bw.Write(raw)
	for _, v := range vocab {
		if strings.Contains(v, "\n") {
			return fmt.Errorf("meaning: token %q has a line break", v)
		}
		bw.WriteString(v + "\n")
	}
	for _, t := range tensors {
		if len(t.Shape) != 2 {
			binary.Write(bw, binary.LittleEndian, t.Data)
			continue
		}
		rows, cols := t.Shape[0], t.Shape[1]
		scales, q := make([]float32, rows), make([]int8, rows*cols)
		for i := range rows {
			var top float32
			for _, x := range t.Data[i*cols : (i+1)*cols] {
				top = max(top, float32(math.Abs(float64(x))))
			}
			scales[i] = top / 127
			for j, x := range t.Data[i*cols : (i+1)*cols] {
				if top > 0 {
					q[i*cols+j] = int8(math.Round(float64(x / scales[i])))
				}
			}
		}
		binary.Write(bw, binary.LittleEndian, scales)
		binary.Write(bw, binary.LittleEndian, q)
	}
	return bw.Flush()
}
