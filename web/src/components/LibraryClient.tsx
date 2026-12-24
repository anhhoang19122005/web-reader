"use client";

import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, Search, Trash2, Upload } from "lucide-react";
import Link from "next/link";
import { useEffect, useRef, useState } from "react";
import { deleteBook, getBooks, restoreBook, uploadBook } from "../lib/api";
import { BookMark } from "./BookMark";
import { Icon } from "./Icon";
import { Button, buttonVariants } from "./ui/button";
import { Card } from "./ui/card";
import { Input } from "./ui/input";
import { NativeSelect } from "./ui/native-select";
import { Progress } from "./ui/progress";

type UploadItem = { name: string; stage: "waiting" | "uploading" | "parsing" | "done" | "error"; error?: string };
const fold = (value: string) => value.normalize("NFD").replace(/[̀-ͯ]/g, "").replace(/đ/g, "d").replace(/Đ/g, "D").toLowerCase();
const stages = { waiting: "Đang chờ", uploading: "Đang tải lên", parsing: "Đang xử lý tệp và tách chương", done: "Đã nhập", error: "Không nhập được" };

export function LibraryClient() {
  const queryClient = useQueryClient();
  const booksQuery = useQuery({ queryKey: ["books"], queryFn: getBooks });
  const [uploads, setUploads] = useState<UploadItem[]>([]);
  const [uploading, setUploading] = useState(false);
  const uploadBusy = useRef(false);
  const fileInput = useRef<HTMLInputElement>(null);
  const [dragging, setDragging] = useState(false);
  const [undo, setUndo] = useState<{ id: string; title: string } | null>(null);
  const [actionError, setActionError] = useState("");
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<"recent" | "title" | "progress" | "chapters">("recent");
  const deleteMutation = useMutation({ mutationFn: deleteBook, onSuccess: (_, id) => {
    const title = booksQuery.data?.find((book) => book.id === id)?.title ?? "Sách";
    setUndo({ id, title }); setActionError("");
    void queryClient.invalidateQueries({ queryKey: ["books"] });
    navigator.serviceWorker?.controller?.postMessage({ type: "REMOVE_BOOK", bookId: id });
  }, onError: (error) => setActionError(error.message) });
  const undoMutation = useMutation({ mutationFn: restoreBook, onSuccess: () => { setUndo(null); void queryClient.invalidateQueries({ queryKey: ["books"] }); }, onError: (error) => setActionError(error.message) });
  useEffect(() => { if (!undo) return; const timer = setTimeout(() => setUndo(null), 15000); return () => clearTimeout(timer); }, [undo]);

  async function importFiles(files: File[]) {
    if (uploadBusy.current || !files.length) return;
    uploadBusy.current = true; setUploading(true);
    setUploads(files.map((file) => ({ name: file.name, stage: "waiting" })));
    const update = (index: number, values: Partial<UploadItem>) => setUploads((items) => items.map((item, i) => i === index ? { ...item, ...values } : item));
    try {
      for (const [index, file] of files.entries()) {
        try { await uploadBook(file, (stage) => update(index, { stage })); update(index, { stage: "done" }); }
        catch (error) { update(index, { stage: "error", error: error instanceof Error ? error.message : "Không thể nhập tệp." }); }
      }
      await queryClient.invalidateQueries({ queryKey: ["books"] });
    } finally { uploadBusy.current = false; setUploading(false); }
  }
  const allBooks = [...(booksQuery.data ?? [])].sort((a, b) => (b.lastReadAt ?? "").localeCompare(a.lastReadAt ?? ""));
  const recent = allBooks.find((book) => book.lastReadAt);
  const isEmpty = booksQuery.data?.length === 0;
  const needle = fold(search.trim());
  const books = allBooks
    .filter((book) => !needle || fold(`${book.title} ${book.author ?? ""}`).includes(needle))
    .sort((a, b) => sort === "title" ? a.title.localeCompare(b.title, "vi") : sort === "progress" ? b.progressPercent - a.progressPercent : sort === "chapters" ? b.chapterCount - a.chapterCount : 0);
  return <main className="min-h-screen app-surface library-page"
    onDragOver={(event) => {
      if (!event.dataTransfer.types.includes("Files")) return;
      event.preventDefault();
      setDragging(true);
    }}
    onDragLeave={(event) => {
      if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget)) setDragging(false);
    }}
    onDrop={(event) => {
      if (!event.dataTransfer.types.includes("Files")) return;
      event.preventDefault();
      setDragging(false);
      void importFiles([...event.dataTransfer.files]);
    }}
  >
    <header className="site-header library-header">
      <span className="wordmark inline-flex items-center gap-2"><BookOpen size={23} aria-hidden="true" /> Gác Sách</span>
      <nav className="library-header-actions" aria-label="Điều hướng thư viện">
        <Link href="/offline" className="subtle">Sách offline</Link>
        <Link href="/account" className="subtle">Tài khoản</Link>
        <Button className="px-3.5" onClick={() => fileInput.current?.click()} disabled={uploading} aria-describedby="library-upload-hint">
          <Upload aria-hidden="true" />{uploading ? "Đang nhập…" : "Nhập sách"}
        </Button>
      </nav>
      <input ref={fileInput} hidden type="file" multiple accept=".epub,.pdf,application/epub+zip,application/pdf" onChange={(event) => {
        void importFiles(Array.from(event.currentTarget.files ?? []));
        event.currentTarget.value = "";
      }} />
    </header>
    <section className="mx-auto max-w-5xl px-5 py-7 md:px-8 md:py-10">
      <div className="mb-6 flex flex-wrap items-baseline justify-between gap-2">
        <h1 className="section-title">Thư viện</h1>
        <p id="library-upload-hint" className="subtle">EPUB hoặc PDF · Tối đa 50 MB mỗi tệp</p>
      </div>
      {recent && <Card className="library-recent gap-3 px-4 py-4 md:px-5" role="region" aria-labelledby="recent-book-heading">
        <h2 id="recent-book-heading" className="font-semibold">Đọc tiếp</h2>
        <div className="library-recent-body">
          <BookMark key={recent.id} title={recent.title} bookId={recent.id} hasCover={recent.hasCover} />
          <div className="min-w-0 wrap-anywhere">
            <h3 className="book-title">{recent.title}</h3>
            <p className="subtle mt-1">{recent.continueChapterTitle || "Chương đang đọc"} · {recent.progressPercent}% cả sách</p>
            <Progress className="mt-3 max-w-sm" value={recent.progressPercent} aria-label={`Tiến độ ${recent.title}`} />
          </div>
          <Link className={buttonVariants({ className: "min-h-11 justify-self-start px-4" })} href={recent.continueChapterId ? `/reader/${recent.id}/${recent.continueChapterId}` : `/library/${recent.id}`}>Đọc tiếp</Link>
        </div>
      </Card>}
      <div className="mt-7 flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="book-title font-semibold">{isEmpty ? "Thư viện đang trống" : "Tất cả sách"}</h2>
        {allBooks.length > 0 && <span className="subtle" aria-live="polite">{needle ? `${books.length}/${allBooks.length}` : books.length} cuốn sách</span>}
      </div>
      {allBooks.length > 0 && <div className="mt-3 flex flex-wrap gap-3">
        <div className="relative min-w-48 flex-1">
          <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" aria-hidden="true" />
          <Input type="search" className="h-11 bg-card pl-9" placeholder="Tìm sách hoặc tác giả" aria-label="Tìm sách" value={search} onChange={(event) => setSearch(event.target.value)} />
        </div>
        {allBooks.length > 1 && <NativeSelect className="min-w-40 [&_select]:h-11 [&_select]:bg-card" aria-label="Sắp xếp sách" value={sort} onChange={(event) => setSort(event.target.value as typeof sort)}>
          <option value="recent">Đọc gần đây</option>
          <option value="title">Tên A–Z</option>
          <option value="progress">Tiến độ cao nhất</option>
          <option value="chapters">Nhiều chương nhất</option>
        </NativeSelect>}
      </div>}
      {isEmpty && <Card className="mt-4 place-items-center px-4 py-9 text-center">
        <BookOpen size={28} className="text-primary" aria-hidden="true" />
        <p className="text-sm text-muted-foreground">Kéo thả sách vào trang hoặc chọn tệp để bắt đầu.</p>
        <Button variant="outline" onClick={() => fileInput.current?.click()} disabled={uploading}>Chọn tệp</Button>
      </Card>}
      {uploads.length > 0 && <ol className="upload-status" aria-live="polite">{uploads.map((item, index) => <li key={index}><strong>{item.name}</strong><span className={item.error ? "error-message" : "subtle"}>{stages[item.stage]}{item.error ? ` · ${item.error}` : ""}</span><progress aria-label={`Tiến trình nhập ${item.name}`} max="3" value={item.stage === "done" ? 3 : item.stage === "uploading" ? 1 : item.stage === "parsing" ? undefined : 0} /></li>)}</ol>}
      {booksQuery.isLoading && <div className="library-skeleton" role="status" aria-label="Đang tải sách">{[1,2,3].map((id) => <div key={id}><span /><div className="reader-skeleton"><div /><div /></div></div>)}</div>}
      {booksQuery.isError && <p className="mt-10 error-message">Không tải được thư viện. <button onClick={() => void booksQuery.refetch()}>Thử lại</button></p>}
      {needle && allBooks.length > 0 && books.length === 0 && <div className="empty-library" role="status"><Icon name="book" /><h2 className="book-title">Không có sách khớp “{search.trim()}”</h2><Button className="mt-4" variant="outline" onClick={() => setSearch("")}>Xóa bộ lọc</Button></div>}
      <div className="library-shelf mt-4 grid grid-cols-2 gap-3 sm:grid-cols-3 sm:gap-4">
        {books.map((book) => <Card key={book.id} className="group/library-book relative gap-1 px-3 py-3 transition-colors hover:ring-primary/45">
          <Link className="grid flex-1 content-start gap-2 rounded-lg wrap-anywhere" href={`/library/${book.id}`}>
            <BookMark title={book.title} bookId={book.id} hasCover={book.hasCover} />
            <h3 className="book-title line-clamp-2 font-semibold">{book.title}</h3>
            <p className="subtle">{[book.author, `${book.chapterCount} chương`].filter(Boolean).join(" · ")}</p>
          </Link>
          <Progress className="mt-2" value={book.progressPercent} aria-label={`Tiến độ ${book.title}`} />
          <div className="flex items-center justify-between gap-1">
            <span className="subtle">{book.progressPercent >= 100 ? "Đã đọc xong" : book.lastReadAt ? `${book.progressPercent}% · Đang đọc` : "Chưa đọc"}</span>
            <Button variant="ghost" size="icon" className="shrink-0 text-muted-foreground hover:text-destructive" aria-label={`Xóa ${book.title}`} disabled={deleteMutation.isPending} onClick={() => deleteMutation.mutate(book.id)}><Trash2 aria-hidden="true" /></Button>
          </div>
        </Card>)}
      </div>
      {actionError && <p className="error-message" role="alert">{actionError}</p>}
    </section>
    {undo && <div className="undo-toast" role="status"><span>Đã xóa “{undo.title}”</span><button disabled={undoMutation.isPending} onClick={() => undoMutation.mutate(undo.id)}>Hoàn tác</button></div>}
    {dragging && <div className="pointer-events-none fixed inset-0 z-40 grid place-items-center bg-background/85 p-5" role="status"><p className="rounded-xl border-2 border-dashed border-primary bg-card px-6 py-10 text-center font-semibold">Thả tệp EPUB hoặc PDF để nhập sách</p></div>}
  </main>;
}
