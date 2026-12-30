# For scripts/build.sh and scripts/apps.sh: . scripts/profile-use.sh; profile_use FILE puts into `use` what the compiler gets for this profile. Nothing if
# there is none, or if it is from another compiler: then nothing fits, as the names of all functions depend on its version.
profile_use() {
    use=
    [ -n "$1" ] && [ -f "$1" ] || return 0
    made=$(head -n 1 "$(dirname "$1")/made-by.txt")
    if [ "$made" = "$(rustc --version)" ]; then
        # With its sum, or cargo wouldn't build other people's crates anew for a new profile.
        use=" -Cprofile-use=$1 --cfg=profile_$(cksum < "$1" | cut -d' ' -f1)"
    else
        echo "warning: the profile ${1#"$PWD/"} is from $made, so this is slower than it could be: that version, or scripts/profile.sh" >&2
    fi
}
