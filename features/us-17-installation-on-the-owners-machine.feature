Feature: US-17 — Installation on the owner's machine
  As the owner, I install and update the tool, its darktable script and its darktable styles
  simply.

  I copy the program into my $PATH and run "photoflow setup". It writes the darktable script
  built into the program, with the program's path, makes darktable load it, and puts photoflow's
  styles next to it; darktable imports the styles it doesn't have yet when it starts. Running
  "photoflow setup" again after copying a new program updates the script.

  Rule: photoflow setup installs the darktable script and the styles

    Scenario: Setup on a darktable without photoflow
      Given a darktable configuration without photoflow's script
      When I run photoflow setup
      Then darktable loads photoflow's script
      And the script runs the program photoflow setup was run with
      And photoflow's styles lie next to the script

    Scenario: My own darktable scripts stay
      Given a darktable configuration whose luarc loads my script "my_script"
      When I run photoflow setup twice
      Then the luarc still loads "my_script"
      And it loads photoflow's script once

    Scenario: Setup updates an older script
      Given a darktable configuration with an older photoflow script
      When I run photoflow setup
      Then the script is the one built into the program

  @darktable-app
  Rule: darktable imports photoflow's styles when it starts

    Scenario: Styles darktable doesn't have yet are imported
      Given darktable was started after photoflow setup, without photoflow's styles
      Then darktable has the style "photoflow Druck v1"
      And darktable still has all the styles it had before
      And the script runs the program photoflow setup was run with
