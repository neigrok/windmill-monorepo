# Names each .rs comment that goes past one line, each doc comment and each `§` cite; exits 1 if it names one.
# Its caller names whose sources these are, `-v place='the library'` or `-v place='the service'`, for each message.

BEGIN {
    broken = 0
    run_length = 0
    if (place == "") {
        print "check-comments.awk: place is empty, so no message could say whose rule a comment breaks; pass -v place=..."
        broken = 1
        exit
    }
}

function end_run() {
    if (run_length > 1) {
        printf "check-dependencies.sh: %s:%d: a comment goes on for %d lines, but each in %s is one line\n", \
            file, run_start, run_length, place
        broken = 1
    }
    run_length = 0
}

FNR == 1 {
    end_run()
    file = FILENAME
}

/^[ \t]*\/\/(!|\/([^\/]|$))/ {
    match($0, /\/\/[\/!]/)
    printf "check-dependencies.sh: %s:%d: `%s` opens a doc comment, but %s writes none\n", \
        FILENAME, FNR, substr($0, RSTART, RLENGTH), place
    broken = 1
}

index($0, "//") > 0 && index(substr($0, index($0, "//")), "§") > 0 {
    printf "check-dependencies.sh: %s:%d: a comment cites a section (`§`), which belongs in a commit message\n", \
        FILENAME, FNR
    broken = 1
}

/^[ \t]*\/\// {
    if (run_length == 0) {
        run_start = FNR
    }
    run_length++
    next
}

{
    end_run()
}

END {
    end_run()
    exit broken
}
