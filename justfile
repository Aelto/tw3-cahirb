rtti_dump := "./rtti.xml"
gamescripts := "/mnt/d/programs/Steam/steamapps/common/The Witcher 3/depot/scripts"

compile_output := "./precompiled.rsblob"
compile_scripts := "/mnt/d/dev/github/tw3-3d-markers-collection/release/precompiled/mods/mod3dmarkerscollection_precompiled/content/scripts"

# Compile a mod and its scripts into a precompiled.rsblob file.
# You may have to edit the path variables
compile:
    cargo run compile "{{ compile_output }}" "{{ gamescripts }}" "{{ rtti_dump }}" "{{ compile_scripts }}"

compile_example_hoisted_variables:
    @ cargo run compile "{{ compile_output }}" "{{ gamescripts }}" "{{ rtti_dump }}" ./mods-example/modVariableHoisted
    @ cargo run decompile instructions

roundtrip_rsblob := "/mnt/d/dev/github/tw3-3d-markers-collection/release/precompiled/mods/mod3dmarkerscollection_precompiled/content/precompiled.rsblob"
roundtrip:
    cargo run roundtrip "{{ roundtrip_rsblob }}"

compare_first := "/mnt/d/dev/github/tw3-3d-markers-collection/release/precompiled/mods/mod3dmarkerscollection_precompiled/content/precompiled.rsblob"
compare_second := "./precompiled.rsblob"
compare:
    cargo run compare bytes "{{ compare_first }}" "{{ compare_second }}"

compare_ast:
    cargo run compare ast "{{ compare_first }}" "{{ compare_second }}" "./ast-comparison"
