use super::*;
use noiets_editor::PrintDocument;
use output::Output;

mod output;
mod print;
#[cfg(test)]
mod tests;

impl WritingWindow {
    pub(super) fn export_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let vault = editor.vault();
        let Some(note) = vault.current_path() else {
            return;
        };
        let path = vault.root().join(note).with_extension("pdf");
        let document = editor.print_document();
        let picker = cx.prompt_for_new_path(
            path.parent().unwrap(),
            path.file_name().and_then(|name| name.to_str()),
        );
        self.prompting = true;
        cx.spawn_in(window, async move |this, cx| {
            let choice = match picker.await {
                Ok(Ok(Some(path))) => Output::choose(path).map(Some),
                Ok(Err(error)) => Err(io::Error::other(error)),
                _ => Ok(None),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                match choice {
                    Ok(Some(output)) => this.prepare_pdf(output, document, window, cx),
                    Ok(None) => (),
                    Err(error) => {
                        this.show_error("Cannot export PDF", &error.to_string(), window, cx)
                    }
                }
            });
        })
        .detach();
    }

    fn prepare_pdf(
        &mut self,
        output: Output,
        document: PrintDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !output.replacing() {
            return self.start_pdf(output, document, window, cx);
        }
        self.prompting = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Replace the existing PDF?",
            Some(&output.path.to_string_lossy()),
            &["Cancel", "Replace"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let replace = matches!(answer.await, Ok(1));
            let _ = this.update_in(cx, |this, window, cx| {
                this.prompting = false;
                if replace {
                    this.start_pdf(output, document, window, cx);
                }
            });
        })
        .detach();
    }

    fn start_pdf(
        &mut self,
        output: Output,
        document: PrintDocument,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let background = cx.background_executor().clone();
        self.pdf_export = Some(cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let html = background.spawn(async move { document.html() }).await?;
                let pdf = print::render(html).await?;
                background.spawn(async move { output.save(&pdf) }).await
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.pdf_export = None;
                if let Err(error) = result {
                    drop(window.prompt(
                        PromptLevel::Critical,
                        "Cannot export PDF",
                        Some(&error.to_string()),
                        &["OK"],
                        cx,
                    ));
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
