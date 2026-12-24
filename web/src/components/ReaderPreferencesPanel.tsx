"use client";

import type { RefObject } from "react";
import { defaultPreferences, readingThemes, themeSwatchStyle, useReadingPreferences } from "../lib/reading-preferences";
import { readingFonts, type ReadingFont } from "../lib/reading-fonts";
import { matchingPreset, readingTemplates, typographyPresets } from "../lib/reading-presets";
import { AtmosphereControls } from "./ReadingAtmosphere";
import { Button } from "./ui/button";
import { NativeSelect } from "./ui/native-select";
import { Sheet, SheetContent, SheetHeader, SheetTitle } from "./ui/sheet";
import { Slider } from "./ui/slider";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "./ui/tabs";

export function ReaderPreferencesPanel({ open, onOpenChange, trigger }: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger: RefObject<HTMLElement | null>;
}) {
  const { theme, font, fontSize, lineHeight, columnWidth, syncStatus } = useReadingPreferences();
  const activePreset = matchingPreset({ font, fontSize, lineHeight, columnWidth });

  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent
        side="bottom"
        finalFocus={trigger}
        className="reader-panel reader-preferences-sheet"
      >
        <SheetHeader className="px-5 pt-5 pb-0 pr-14">
          <SheetTitle className="book-title font-semibold">Chữ &amp; không gian</SheetTitle>
        </SheetHeader>
        <div className="reader-panel-scroll">
          <Tabs defaultValue="text">
            <TabsList className="h-11 w-full" aria-label="Tùy chỉnh trang đọc">
              <TabsTrigger value="text">Chữ</TabsTrigger>
              <TabsTrigger value="appearance">Giao diện</TabsTrigger>
            </TabsList>
            <TabsContent value="text" className="grid gap-5 pt-4">
              <label className="grid gap-2 font-medium">
                Phông chữ
                <NativeSelect className="w-full [&_select]:h-11" value={font} onChange={(event) => useReadingPreferences.setState({ font: event.target.value as ReadingFont })}>
                  {readingFonts.map((option) => <option key={option.id} value={option.id}>{option.label}</option>)}
                </NativeSelect>
              </label>
              <div>
                <div className="flex justify-between gap-2 font-medium"><span>Cỡ chữ</span><span className="tabular-nums">{fontSize} px</span></div>
                <Slider aria-label="Cỡ chữ" min={16} max={28} step={1} value={fontSize} onValueChange={(value) => useReadingPreferences.setState({ fontSize: value })} />
              </div>
              <div>
                <div className="flex justify-between gap-2 font-medium"><span>Giãn dòng</span><span className="tabular-nums">{lineHeight.toFixed(1)}</span></div>
                <Slider aria-label="Giãn dòng" min={1.5} max={2.2} step={0.1} value={lineHeight} onValueChange={(value) => useReadingPreferences.setState({ lineHeight: value })} />
              </div>
              <label className="grid gap-2 font-medium">
                Độ rộng dòng
                <NativeSelect className="w-full [&_select]:h-11" value={columnWidth} onChange={(event) => useReadingPreferences.setState({ columnWidth: Number(event.target.value) as 60 | 68 | 75 })}>
                  {[60, 68, 75].map((width) => <option key={width} value={width}>{width} ký tự</option>)}
                </NativeSelect>
              </label>
              <div>
                <p className="mb-2 text-muted-foreground">Bộ cài đặt nhanh</p>
                <div className="grid grid-cols-2 gap-2" role="group" aria-label="Bộ cài đặt nhanh">
                  {typographyPresets.map((preset) => (
                    <Button key={preset.id} variant="outline" className="min-h-11 aria-pressed:border-primary aria-pressed:bg-accent" title={preset.hint} aria-pressed={activePreset === preset.id} onClick={() => useReadingPreferences.setState({ font: preset.font, fontSize: preset.fontSize, lineHeight: preset.lineHeight, columnWidth: preset.columnWidth })}>{preset.name}</Button>
                  ))}
                </div>
              </div>
              <Button variant="ghost" className="min-h-11 justify-self-start" onClick={() => {
                const { font, fontSize, lineHeight, columnWidth } = defaultPreferences;
                useReadingPreferences.setState({ font, fontSize, lineHeight, columnWidth });
              }}>Đặt lại kiểu chữ</Button>
            </TabsContent>
            <TabsContent value="appearance" className="grid gap-4 pt-4">
              <div>
                <p className="mb-2 text-muted-foreground">Mẫu phối sẵn</p>
                <div className="grid gap-2" role="group" aria-label="Mẫu giao diện">
                  {readingTemplates.map((template) => {
                    const values = template.preferences;
                    const selected = theme === values.theme && font === values.font && fontSize === values.fontSize
                      && lineHeight === values.lineHeight && columnWidth === values.columnWidth;
                    const palette = readingThemes.find((option) => option.id === values.theme);
                    return (
                      <Button key={template.id} variant="outline" className="h-auto min-h-14 justify-start gap-3 p-2 text-left whitespace-normal aria-pressed:border-primary aria-pressed:bg-accent" aria-pressed={selected} onClick={() => useReadingPreferences.setState(values)}>
                        {palette && <span className="h-10 w-12 shrink-0 rounded border border-border" aria-hidden="true" style={themeSwatchStyle(palette)} />}
                        <span className="grid gap-0.5">
                          <strong>{template.name}</strong>
                          <span className="text-xs text-muted-foreground">{template.description}</span>
                        </span>
                      </Button>
                    );
                  })}
                </div>
              </div>
              <div>
                <p className="mb-2 text-muted-foreground">Màu nền riêng</p>
                <div className="theme-options" role="group" aria-label="Màu nền riêng">
                  {readingThemes.map((option) => (
                    <Button key={option.id} variant="outline" className="min-h-11 aria-pressed:border-primary aria-pressed:bg-accent" aria-pressed={theme === option.id} onClick={() => useReadingPreferences.setState({ theme: option.id })}>
                      <span className="theme-swatch" aria-hidden="true" style={themeSwatchStyle(option)} />{option.name}
                    </Button>
                  ))}
                </div>
              </div>
              <details className="player-settings">
                <summary>Âm nền và hiệu ứng chuyển động</summary>
                <AtmosphereControls />
              </details>
            </TabsContent>
          </Tabs>
          <p className="mt-3 subtle" role="status">{syncStatus === "saved" ? "Đã đồng bộ tùy chỉnh" : syncStatus === "offline" ? "Đang dùng cấu hình trên máy · sẽ đồng bộ khi có kết nối" : "Đang đồng bộ tùy chỉnh…"}</p>
          <p className="mt-2 subtle">Phím tắt: F tập trung · T mục lục · D đổi giao diện · ← → đổi chương</p>
        </div>
      </SheetContent>
    </Sheet>
  );
}
