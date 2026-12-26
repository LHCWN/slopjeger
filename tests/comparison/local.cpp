// Positive and negative controls for the local comparison.
int cloned(bool ready) {
    if (ready) return 1;
    else return 1;
}

int distinct(bool ready) {
    if (ready) return 1;
    else return 2;
}

bool chained(int a, int b, int c) { return a < b < c; }
bool bounded(int a, int b, int c) { return a < b && b < c; }

bool save() {
    // TODO implement persistence
    return true;
}

bool available() { return true; }
