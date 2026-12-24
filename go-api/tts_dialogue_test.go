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

func TestDialogueImportedEPUBFormats(t *testing.T) {
	cases := []struct {
		name, text string
		want       []string
	}{
		{
			"line breaks inside speech and before tag",
			"Cô Lan đứng dậy.\n\n“Chờ một chút.\nTôi quay lại ngay.”\n\nLan bình tĩnh nói.",
			[]string{"Lan/female:Chờ một chút. Tôi quay lại ngay."},
		},
		{
			"reversed curly closing mark",
			"Anh Minh dừng lại.\n\n“Ta đi trước. “ Minh hít sâu một hơi, ngưng trọng nói.\n\n“Được.” Cô khẽ đáp.",
			[]string{"Minh/male:Ta đi trước.", "/female:Được."},
		},
		{
			"colon introduces only the upcoming quote",
			"“Chưa hiểu.”\n\nAnh Minh nhẹ nhàng gật đầu nói: “Để tôi giải thích.”",
			[]string{"Minh/male:Để tôi giải thích."},
		},
		{
			"honorific before and after the same name",
			"“Đợi ở đây.” Lan sư tỷ bình tĩnh nói.\n\nSư tỷ Lan quay đầu nói: “Tôi về ngay.”",
			[]string{"Lan/female:Đợi ở đây.", "Lan/female:Tôi về ngay."},
		},
		{
			"description used as subject",
			"“Theo ta.” Hắc y mỹ phụ lên tiếng.\n\n“Chờ chút đã.” Lão giả trầm giọng đáp.",
			[]string{"/female:Theo ta.", "/male:Chờ chút đã."},
		},
		{
			"term in single curly quotes",
			"“Tôi đã thấy ‘Ngọc ấn’.” Giọng nói của cô Lan vang lên.",
			[]string{"Lan/female:Tôi đã thấy ‘Ngọc ấn’."},
		},
		{
			"no ghost speaker or hearsay attribution",
			"“Chờ chút.” Giọng nói sang sảng.\n\n“Được rồi.” Lan nghe Minh nói vậy.",
			nil,
		},
		{
			"recover after missing straight closing mark",
			"Anh Minh và cô Lan đứng im.\n\n\"Lời này thiếu dấu đóng.\n\n\"Tôi biết rồi.\" Lan đáp.",
			[]string{"Lan/female:Tôi biết rồi."},
		},
		{
			"repeat narrator pronoun evidence",
			"Minh bước qua cửa. Hắn đưa tay lên. Minh quan sát mặt đất. Hắn đứng lặng.\n\n“Ta hiểu rồi.” Minh nói.",
			[]string{"Minh/male:Ta hiểu rồi."},
		},
		{
			"short titled name linked only to a unique longer name",
			"Nàng đi cùng Hàn Lập qua sân.\n\n“Chờ đã.” Hàn sư đệ nhắc rồi nói.\n\n“Ta hiểu.” Hàn Lập đáp.",
			[]string{"Hàn Lập/male:Chờ đã.", "Hàn Lập/male:Ta hiểu."},
		},
		{
			"short titled name stays separate with ambiguous surname",
			"Nàng gặp Hàn Lập và Hàn Minh qua sân.\n\n“Chờ đã.” Hàn sư đệ nói.",
			[]string{"Hàn/male:Chờ đã."},
		},
		{
			"a named form of address gives evidence about the addressee only",
			"Nguyên Dao bước theo Hàn Lập.\n\n“Hàn huynh, đợi một chút.” Nguyên Dao khẽ nói.\n\n“Được.” Hàn Lập đáp.",
			[]string{"Nguyên Dao/:Hàn huynh, đợi một chút.", "Hàn Lập/male:Được."},
		},
		{
			"capitalized narrative nouns do not become speakers",
			"“Chờ chút.” Ánh mắt người kia thoáng động rồi nói tiếp.\n\n“Xong rồi.” Những người kia đồng loạt cười.",
			nil,
		},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			chunks := dialogueChunks(test.text)
			source := utf16.Encode([]rune(test.text))
			var got []string
			end := 0
			for i, chunk := range chunks {
				if chunk.ChunkIndex != i || chunk.StartCharacter < end || chunk.EndCharacter > len(source) {
					t.Fatalf("invalid source offsets: %+v", chunk)
				}
				end = chunk.EndCharacter
				original := string(utf16.Decode(source[chunk.StartCharacter:chunk.EndCharacter]))
				if strings.Join(strings.Fields(original), "") != strings.Join(strings.Fields(chunk.Text), "") {
					t.Fatalf("source %q does not match %q", original, chunk.Text)
				}
				if chunk.Speaker != "" || chunk.Role != "" {
					text := strings.Trim(strings.Join(strings.Fields(chunk.Text), " "), "\"“”«» ")
					got = append(got, chunk.Speaker+"/"+chunk.Role+":"+text)
				}
			}
			if !reflect.DeepEqual(got, test.want) {
				t.Fatalf("attribution = %q, want %q", got, test.want)
			}
		})
	}
}

func TestDialogueRoutesConsecutiveDashTurnsWithoutPunctuationOnlyAudio(t *testing.T) {
	chunks := dialogueChunks("— Đợi tôi. — cô nói.\n— Được. — anh đáp.\n\n“Đi thôi.” cô nói.")
	for _, chunk := range chunks {
		if strings.Trim(chunk.Text, " —–-.,!?\n\t") == "" {
			t.Fatalf("punctuation-only audio: %+v", chunk)
		}
	}
	if len(chunks) == 0 || chunks[0].Role != "female" || chunks[0].StartCharacter != 2 {
		t.Fatalf("missing first dash turn: %+v", chunks)
	}
}
