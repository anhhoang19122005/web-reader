package readerapi

import (
	"reflect"
	"strings"
	"testing"
	"unicode/utf16"
)

func TestDialogueChunksKeepRolesAndOffsets(t *testing.T) {
	text := "📖 Cô Lan đứng cạnh anh Minh.\n“Đi thôi,” Lan nói. “Chờ một chút,” Minh đáp.\n— Được rồi! — cô đáp.\n“Anh đã hiểu.”"
	chunks := dialogueChunks(text)
	var spoken []string
	source := utf16.Encode([]rune(text))
	end := 0
	for i, chunk := range chunks {
		if chunk.ChunkIndex != i || chunk.StartCharacter < end || chunk.EndCharacter > len(source) {
			t.Fatalf("invalid span: %+v", chunk)
		}
		original := string(utf16.Decode(source[chunk.StartCharacter:chunk.EndCharacter]))
		if strings.Join(strings.Fields(original), "") != strings.Join(strings.Fields(chunk.Text), "") {
			t.Fatalf("span %q cannot represent chunk %q", original, chunk.Text)
		}
		if chunk.Role != "" {
			spoken = append(spoken, chunk.Role+":"+chunk.Text)
		}
		end = chunk.EndCharacter
	}
	want := []string{"female:“Đi thôi,”", "male:“Chờ một chút,”", "female:Được rồi!"}
	if !reflect.DeepEqual(spoken, want) {
		t.Fatalf("cast = %q, want %q", spoken, want)
	}
}

func TestDialogueChunksKeepAmbiguousPassagesWithNarrator(t *testing.T) {
	for _, text := range []string{
		"Cô An và anh Bình ngồi xuống. Cô An nói: “Đi thôi.” anh Bình đáp.",
		"“Anh Minh đợi tôi!” Một người nói.",
		"Chương chỉ có lời kể. " + strings.Repeat("Mây bay. ", 100),
	} {
		if got, want := dialogueChunks(text), chunkText(text); !reflect.DeepEqual(got, want) {
			t.Fatalf("ambiguous text changed chunks: %q", text)
		}
	}
}

func TestDialogueExposesNamedSpeakerWithoutGuessingRole(t *testing.T) {
	chunks := dialogueChunks("Nhân vật bước vào phòng. “Anh đi đâu?” Lan hỏi.")
	for _, chunk := range chunks {
		if chunk.Speaker == "Lan" && chunk.Role == "" {
			return
		}
	}
	t.Fatalf("missing named speaker with narrator fallback: %+v", chunks)
}
