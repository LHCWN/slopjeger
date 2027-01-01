use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// A half-open byte range in an original snapshot file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SourceSpan {
    pub path: Arc<Path>,
    pub bytes: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Expansion {
    pub name: String,
    pub invocation: SourceSpan,
    /// Replacement-list spelling. Explicitly configured values have no source definition.
    pub replacement: Option<SourceSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    /// Present only for exact contiguous spelling, with no synthetic bytes.
    pub spelling: Option<SourceSpan>,
    pub expansion: Option<Arc<Expansion>>,
}

#[derive(Debug)]
pub(super) struct Segment {
    pub output: Range<usize>,
    pub origin: Origin,
}

#[derive(Debug, Default)]
pub(super) struct Origins(Vec<Segment>);

impl Origins {
    pub(super) fn truncate(&mut self, end: usize) {
        let keep = self.0.partition_point(|part| part.output.start < end);
        self.0.truncate(keep);
        if let Some(last) = self.0.last_mut().filter(|part| part.output.end > end) {
            if let Some(spelling) = &mut last.origin.spelling {
                spelling.bytes.end -= last.output.end - end;
            }
            last.output.end = end;
        }
    }

    pub fn push(&mut self, output: Range<usize>, origin: Origin) {
        if let Some(last) = self.0.last_mut() {
            if last.output.end == output.start && last.origin.expansion == origin.expansion {
                if let (Some(left), Some(right)) = (&mut last.origin.spelling, &origin.spelling) {
                    if left.path == right.path && left.bytes.end == right.bytes.start {
                        last.output.end = output.end;
                        left.bytes.end = right.bytes.end;
                        return;
                    }
                }
            }
        }
        self.0.push(Segment { output, origin });
    }

    pub fn lookup(&self, output: Range<usize>) -> Option<Origin> {
        if output.is_empty() {
            return None;
        }
        let start = self
            .0
            .partition_point(|segment| segment.output.end <= output.start);
        let first = self.0.get(start)?;
        let mut expansion = first.origin.expansion.clone();
        let mut spelling: Option<SourceSpan> = None;
        let mut continuous = true;
        let mut cursor = output.start;
        for part in &self.0[start..] {
            if cursor < part.output.start {
                return None;
            }
            if expansion != part.origin.expansion {
                expansion = None;
            }
            let end = output.end.min(part.output.end);
            if continuous {
                continuous = match &part.origin.spelling {
                    Some(span) => {
                        let lo = span.bytes.start + cursor - part.output.start;
                        let hi = lo + end - cursor;
                        match &mut spelling {
                            Some(prior) if prior.path == span.path && prior.bytes.end == lo => {
                                prior.bytes.end = hi;
                                true
                            }
                            Some(_) => false,
                            None => {
                                spelling = Some(SourceSpan {
                                    path: Arc::clone(&span.path),
                                    bytes: lo..hi,
                                });
                                true
                            }
                        }
                    }
                    None => false,
                };
            }
            if end == output.end {
                let spelling = spelling.filter(|_| continuous);
                return (spelling.is_some() || expansion.is_some()).then_some(Origin {
                    spelling,
                    expansion,
                });
            }
            cursor = end;
        }
        None
    }
}
