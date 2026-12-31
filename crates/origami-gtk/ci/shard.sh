# Sourced by native.sh. `mine NAME` succeeds when NAME is in the ALL list and this job's SHARD=I/N takes it,
# the list being dealt out round robin; with no SHARD the whole list is mine.
mine() {
  i=0
  for x in $ALL; do
    if [ "$x" = "$1" ]; then
      [ -z "${SHARD:-}" ] || [ $((i % ${SHARD#*/})) -eq "${SHARD%/*}" ]
      return
    fi
    i=$((i + 1))
  done
  return 1
}
